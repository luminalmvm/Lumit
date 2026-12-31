pub(super) mod operations;

use crate::expression::budget;
use std::cell::RefCell;
use std::rc::Rc;

use super::ae::{Ae, Host};
use super::parse::{Binary, Expr, Function, Logical, Pattern, Program, Stmt, Sym, Unary};

const MAX_CALL_DEPTH: u32 = 64;
pub(super) const MAX_ITEMS: usize = 16_384;
const MAX_TEXT_BYTES: usize = 1 << 20;
/// How far a list inside a list is followed when it is read as text or as a
/// number. A list can hold itself, so this is also what stops that going
/// round for ever.
const MAX_LIST_DEPTH: u32 = 16;

#[derive(Clone)]
pub(super) enum Value {
    Undefined,
    Null,
    Bool(bool),
    Num(f64),
    Str(Rc<str>),
    Array(Rc<RefCell<Vec<Value>>>),
    Object(Rc<RefCell<Fields>>),
    Func(Rc<Closure>),
    /// A built-in, as the thing it was reached on and its name: `Math.floor`,
    /// `list.push`, and `wiggle` on its own (reached on the global object).
    Bound(Rc<(Value, Rc<str>)>),
    Host(Host),
}

/// An object's fields, in the order they were written.
pub(super) type Fields = Vec<(Rc<str>, Value)>;

pub(super) struct Closure {
    func: Rc<Function>,
    env: Rc<Env>,
}

pub(super) enum Abort {
    Error(String),
    Throw(Value),
}

pub(super) type Res<T> = Result<T, Abort>;

pub(super) fn fail<T>(why: impl Into<String>) -> Res<T> {
    Err(Abort::Error(why.into()))
}

pub(super) struct Env {
    vars: RefCell<Vec<(Sym, Value)>>,
    parent: Option<Rc<Env>>,
    /// Whether this is a function's own scope (or the program's), which is
    /// where a `var` lands however deep the block it was written in.
    function: bool,
}

impl Env {
    fn new(parent: Option<Rc<Env>>, function: bool) -> Rc<Env> {
        Rc::new(Env {
            vars: RefCell::new(Vec::new()),
            parent,
            function,
        })
    }

    fn has_own(&self, sym: Sym) -> bool {
        self.vars.borrow().iter().any(|(s, _)| *s == sym)
    }

    fn get(&self, sym: Sym) -> Option<Value> {
        let mut env = self;
        loop {
            if let Some((_, value)) = env.vars.borrow().iter().find(|(s, _)| *s == sym) {
                return Some(value.clone());
            }
            env = env.parent.as_deref()?;
        }
    }

    /// Write to a name that exists somewhere up the chain. `false` when none
    /// does.
    fn set(&self, sym: Sym, value: &Value) -> bool {
        let mut env = self;
        loop {
            if let Some((_, slot)) = env.vars.borrow_mut().iter_mut().find(|(s, _)| *s == sym) {
                *slot = value.clone();
                return true;
            }
            match env.parent.as_deref() {
                Some(parent) => env = parent,
                None => return false,
            }
        }
    }

    fn define(&self, sym: Sym, value: Value) {
        let mut vars = self.vars.borrow_mut();
        match vars.iter_mut().find(|(s, _)| *s == sym) {
            Some((_, slot)) => *slot = value,
            None => vars.push((sym, value)),
        }
    }

    fn function_scope(self: &Rc<Env>) -> Rc<Env> {
        let mut env = self.clone();
        while !env.function {
            match &env.parent {
                Some(parent) => env = parent.clone(),
                None => break,
            }
        }
        env
    }
}

enum Place<'e> {
    Name(&'e Expr, Sym),
    Field(Value, &'e Rc<str>),
    Item(Value, Value),
}

enum Flow {
    Next,
    Break,
    Continue,
    Return(Value),
}

pub(super) struct Interp<'a> {
    program: &'a Program,
    pub(super) ae: Ae<'a>,
    calls: u32,
    /// The value of the last expression statement that ran, which is what an
    /// expression answers with.
    last: Value,
    root: Rc<Env>,
    /// Everything made during the run that can hold a reference to something
    /// else. A list that holds itself, or a function that closes over the
    /// scope it lives in, would otherwise never be freed, and this runs
    /// tens of thousands of times a second. They are emptied when the run ends.
    heap: Vec<Value>,
    scopes: Vec<Rc<Env>>,
    held: Vec<Value>,
}

fn has_method(on: &Value, name: &str) -> bool {
    match on {
        Value::Array(_) => ARRAY_METHODS.contains(&name),
        Value::Str(_) => TEXT_METHODS.contains(&name),
        Value::Num(_) => matches!(name, "toFixed" | "toString"),
        _ => false,
    }
}

const ARRAY_METHODS: [&str; 21] = [
    "push",
    "pop",
    "shift",
    "unshift",
    "slice",
    "concat",
    "indexOf",
    "includes",
    "lastIndexOf",
    "join",
    "reverse",
    "map",
    "filter",
    "forEach",
    "some",
    "every",
    "find",
    "findIndex",
    "reduce",
    "sort",
    "toString",
];
const TEXT_METHODS: [&str; 19] = [
    "toUpperCase",
    "toLowerCase",
    "trim",
    "toString",
    "indexOf",
    "lastIndexOf",
    "includes",
    "startsWith",
    "endsWith",
    "charAt",
    "charCodeAt",
    "slice",
    "substring",
    "substr",
    "split",
    "replace",
    "repeat",
    "padStart",
    "padEnd",
];

impl Drop for Interp<'_> {
    fn drop(&mut self) {
        for value in self.heap.drain(..) {
            match value {
                Value::Array(items) => items.borrow_mut().clear(),
                Value::Object(fields) => fields.borrow_mut().clear(),
                _ => {}
            }
        }
        for env in self.scopes.drain(..) {
            env.vars.borrow_mut().clear();
        }
    }
}

impl<'a> Interp<'a> {
    pub(super) fn new(program: &'a Program, ae: Ae<'a>) -> Self {
        let root = Env::new(None, true);
        Interp {
            program,
            ae,
            calls: 0,
            last: Value::Undefined,
            scopes: vec![root.clone()],
            root,
            heap: Vec::new(),
            held: Vec::new(),
        }
    }

    pub(super) fn run(&mut self) -> Result<Value, String> {
        let program = self.program;
        let root = self.root.clone();
        let done = self.block(&program.body, &root);
        match done {
            Ok(Flow::Return(value)) => Ok(value),
            Ok(_) => Ok(std::mem::replace(&mut self.last, Value::Undefined)),
            Err(Abort::Error(why)) => Err(why),
            Err(Abort::Throw(value)) => Err(match self.plain(value) {
                Ok(value) => self.text(&value),
                Err(_) => "the expression threw".into(),
            }),
        }
    }

    fn step(&mut self) -> Res<()> {
        if budget::too_deep() {
            return fail(budget::TOO_DEEP);
        }
        self.spend(1)
    }

    pub(super) fn spend(&mut self, work: usize) -> Res<()> {
        let work = u32::try_from(work).unwrap_or(u32::MAX);
        if !budget::charge(work) {
            return fail("the expression ran for too long");
        }
        Ok(())
    }

    pub(super) fn array(&mut self, items: Vec<Value>) -> Res<Value> {
        if items.len() > MAX_ITEMS {
            return fail("a list too long to hold");
        }
        // Every list made is kept until the run ends, so each is paid for.
        self.spend(items.len())?;
        let value = Value::Array(Rc::new(RefCell::new(items)));
        self.heap.push(value.clone());
        Ok(value)
    }

    pub(super) fn numbers(&mut self, items: &[f64]) -> Res<Value> {
        self.array(items.iter().map(|n| Value::Num(*n)).collect())
    }

    pub(super) fn object(&mut self, fields: Fields) -> Value {
        let value = Value::Object(Rc::new(RefCell::new(fields)));
        self.heap.push(value.clone());
        value
    }

    fn string(&mut self, text: String) -> Res<Value> {
        if text.len() > MAX_TEXT_BYTES {
            return fail("text too long to hold");
        }
        self.spend(text.len() / 16)?;
        Ok(Value::Str(Rc::from(text.as_str())))
    }

    fn block(&mut self, body: &[Stmt], env: &Rc<Env>) -> Res<Flow> {
        // A function can be called above the line it is written on.
        for stmt in body {
            if let Stmt::Function(func) = stmt {
                let closure = self.closure(func, env);
                if let Some(name) = func.name {
                    env.define(name, closure);
                }
            }
        }
        for stmt in body {
            match self.exec(stmt, env)? {
                Flow::Next => {}
                other => return Ok(other),
            }
        }
        Ok(Flow::Next)
    }

    fn scoped(&mut self, body: &[Stmt], env: &Rc<Env>) -> Res<Flow> {
        let own = body.iter().any(|s| {
            matches!(
                s,
                Stmt::Function(_)
                    | Stmt::Var {
                        block_scoped: true,
                        ..
                    }
            )
        });
        if own {
            let inner = Env::new(Some(env.clone()), false);
            self.block(body, &inner)
        } else {
            self.block(body, env)
        }
    }

    fn closure(&mut self, func: &Rc<Function>, env: &Rc<Env>) -> Value {
        self.scopes.push(env.clone());
        Value::Func(Rc::new(Closure {
            func: func.clone(),
            env: env.clone(),
        }))
    }

    fn exec(&mut self, stmt: &Stmt, env: &Rc<Env>) -> Res<Flow> {
        self.step()?;
        match stmt {
            Stmt::Empty | Stmt::Function(_) => {}
            Stmt::Expr(expr) => self.last = self.eval(expr, env)?,
            Stmt::Var {
                block_scoped,
                decls,
            } => {
                let scope = if *block_scoped {
                    env.clone()
                } else {
                    env.function_scope()
                };
                for (pattern, init) in decls {
                    let value = match init {
                        Some(init) => Some(self.eval(init, env)?),
                        None => None,
                    };
                    match pattern {
                        Pattern::Name(name) => match value {
                            Some(value) => scope.define(*name, value),
                            // `var x;` over an `x` that already holds
                            // something leaves it alone.
                            None if *block_scoped || !scope.has_own(*name) => {
                                scope.define(*name, Value::Undefined);
                            }
                            None => {}
                        },
                        Pattern::Array(names) => {
                            let value = self.plain(value.unwrap_or(Value::Undefined))?;
                            let Value::Array(items) = value else {
                                return fail("only a list can be unpacked");
                            };
                            for (i, name) in names.iter().enumerate() {
                                if let Some(name) = name {
                                    let item = items.borrow().get(i).cloned();
                                    scope.define(*name, item.unwrap_or(Value::Undefined));
                                }
                            }
                        }
                    }
                }
            }
            Stmt::Return(value) => {
                let value = match value {
                    Some(value) => self.eval(value, env)?,
                    None => Value::Undefined,
                };
                return Ok(Flow::Return(value));
            }
            Stmt::If(test, then, other) => {
                let test = self.eval(test, env)?;
                if self.truthy(test)? {
                    return self.exec(then, env);
                } else if let Some(other) = other {
                    return self.exec(other, env);
                }
            }
            Stmt::Block(body) => return self.scoped(body, env),
            Stmt::While(test, body) => loop {
                self.step()?;
                let test = self.eval(test, env)?;
                if !self.truthy(test)? {
                    break;
                }
                match self.exec(body, env)? {
                    Flow::Break => break,
                    Flow::Return(value) => return Ok(Flow::Return(value)),
                    Flow::Next | Flow::Continue => {}
                }
            },
            Stmt::DoWhile(body, test) => loop {
                self.step()?;
                match self.exec(body, env)? {
                    Flow::Break => break,
                    Flow::Return(value) => return Ok(Flow::Return(value)),
                    Flow::Next | Flow::Continue => {}
                }
                let test = self.eval(test, env)?;
                if !self.truthy(test)? {
                    break;
                }
            },
            Stmt::For {
                init,
                test,
                update,
                body,
            } => {
                let scope = Env::new(Some(env.clone()), false);
                if let Some(init) = init {
                    self.exec(init, &scope)?;
                }
                loop {
                    self.step()?;
                    if let Some(test) = test {
                        let test = self.eval(test, &scope)?;
                        if !self.truthy(test)? {
                            break;
                        }
                    }
                    match self.exec(body, &scope)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        Flow::Next | Flow::Continue => {}
                    }
                    if let Some(update) = update {
                        self.eval(update, &scope)?;
                    }
                }
            }
            Stmt::ForEach {
                name,
                block_scoped,
                keys,
                subject,
                body,
            } => {
                let subject = self.eval(subject, env)?;
                let items: Vec<Value> = match self.plain(subject)? {
                    Value::Array(items) if *keys => (0..items.borrow().len())
                        .map(|i| Value::Num(i as f64))
                        .collect(),
                    Value::Array(items) => items.borrow().clone(),
                    Value::Object(fields) if *keys => fields
                        .borrow()
                        .iter()
                        .map(|(k, _)| Value::Str(k.clone()))
                        .collect(),
                    Value::Str(text) if !*keys => text
                        .chars()
                        .map(|c| Value::Str(Rc::from(c.to_string().as_str())))
                        .collect(),
                    _ => return fail("this cannot be looped over"),
                };
                let scope = Env::new(Some(env.clone()), false);
                let holds = if *block_scoped {
                    scope.clone()
                } else {
                    env.function_scope()
                };
                for item in items {
                    self.step()?;
                    holds.define(*name, item);
                    match self.exec(body, &scope)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        Flow::Next | Flow::Continue => {}
                    }
                }
            }
            Stmt::Break => return Ok(Flow::Break),
            Stmt::Continue => return Ok(Flow::Continue),
            Stmt::Throw(value) => {
                let value = self.eval(value, env)?;
                return Err(Abort::Throw(value));
            }
            Stmt::Try {
                body,
                param,
                handler,
                finally,
            } => {
                let mut done = self.scoped(body, env);
                if let (Err(abort), Some(handler)) = (&done, handler) {
                    // Running out of steps is not something to catch: a loop
                    // that never ends inside a `try` would carry on for ever.
                    if !budget::spent_out() {
                        let caught = match abort {
                            Abort::Throw(value) => value.clone(),
                            Abort::Error(why) => {
                                let message = Value::Str(Rc::from(why.as_str()));
                                self.object(vec![(Rc::from("message"), message)])
                            }
                        };
                        let scope = Env::new(Some(env.clone()), false);
                        if let Some(param) = param {
                            scope.define(*param, caught);
                        }
                        done = self.block(handler, &scope);
                    }
                }
                if let Some(finally) = finally {
                    match self.scoped(finally, env)? {
                        Flow::Next => {}
                        other => return Ok(other),
                    }
                }
                return done;
            }
            Stmt::Switch { subject, cases } => {
                let subject = self.eval(subject, env)?;
                let subject = self.plain(subject)?;
                let mut start = None;
                for (i, (test, _)) in cases.iter().enumerate() {
                    if let Some(test) = test {
                        let test = self.eval(test, env)?;
                        let test = self.plain(test)?;
                        if strict_equal(&subject, &test) {
                            start = Some(i);
                            break;
                        }
                    }
                }
                let start = start.or_else(|| cases.iter().position(|(test, _)| test.is_none()));
                if let Some(start) = start {
                    let scope = Env::new(Some(env.clone()), false);
                    for (_, body) in cases.iter().skip(start) {
                        match self.block(body, &scope)? {
                            Flow::Next => {}
                            Flow::Break => break,
                            other => return Ok(other),
                        }
                    }
                }
            }
        }
        Ok(Flow::Next)
    }

    fn eval(&mut self, expr: &Expr, env: &Rc<Env>) -> Res<Value> {
        self.step()?;
        Ok(match expr {
            Expr::Num(n) => Value::Num(*n),
            Expr::Str(s) => Value::Str(s.clone()),
            Expr::Bool(b) => Value::Bool(*b),
            Expr::Null => Value::Null,
            Expr::Ident(sym) => match env.get(*sym) {
                Some(value) => value,
                None => {
                    let program = self.program;
                    let name = program.name(*sym);
                    match self.global(name)? {
                        Some(value) => value,
                        None => return fail(format!("'{name}' is not defined")),
                    }
                }
            },
            Expr::Array(items) => {
                let out = self.arguments(items, env)?;
                self.array(out)?
            }
            Expr::Object(fields) => {
                let made = self.object(Vec::with_capacity(fields.len()));
                for (key, value) in fields {
                    if let Expr::Spread(from) = value {
                        let from = self.eval(from, env)?;
                        if let Value::Object(from) = self.plain(from)? {
                            let from = from.borrow().clone();
                            self.spend(from.len() * (from.len() / 64 + 1))?;
                            for (key, value) in from {
                                self.set_field(made.clone(), &key, value)?;
                            }
                        }
                    } else {
                        let value = self.eval(value, env)?;
                        self.set_field(made.clone(), key, value)?;
                    }
                }
                made
            }
            Expr::Template(pieces) => {
                let mut out = String::new();
                for piece in pieces {
                    match piece {
                        Ok(text) => out.push_str(text),
                        Err(hole) => {
                            let value = self.eval(hole, env)?;
                            let value = self.plain(value)?;
                            out.push_str(&self.text(&value));
                        }
                    }
                }
                self.string(out)?
            }
            Expr::Unary(op, operand) => {
                // `typeof` of a name nobody defined is an answer, not an error.
                if let (Unary::TypeOf, Expr::Ident(sym)) = (op, &**operand) {
                    let program = self.program;
                    if env.get(*sym).is_none() && self.global(program.name(*sym))?.is_none() {
                        return Ok(Value::Str(Rc::from("undefined")));
                    }
                }
                let value = self.eval(operand, env)?;
                self.unary(*op, value)?
            }
            Expr::Update {
                target,
                delta,
                prefix,
            } => {
                let place = self.place(target, env)?;
                let old = self.read(&place, env)?;
                let old = self.number(&old)?;
                self.put(place, Value::Num(old + delta), env)?;
                Value::Num(if *prefix { old + delta } else { old })
            }
            Expr::Binary(op, left, right) => {
                let left = self.eval(left, env)?;
                let right = self.eval(right, env)?;
                self.binary(*op, left, right)?
            }
            Expr::Logical(op, left, right) => {
                let left = self.eval(left, env)?;
                if self.settles(*op, &left)? {
                    left
                } else {
                    self.eval(right, env)?
                }
            }
            Expr::Cond(test, then, other) => {
                let test = self.eval(test, env)?;
                if self.truthy(test)? {
                    self.eval(then, env)?
                } else {
                    self.eval(other, env)?
                }
            }
            Expr::Assign {
                target,
                op,
                logical,
                value,
            } => {
                let place = self.place(target, env)?;
                let value = if let Some(op) = op {
                    let old = self.read(&place, env)?;
                    let value = self.eval(value, env)?;
                    self.binary(*op, old, value)?
                } else if let Some(logical) = logical {
                    let old = self.read(&place, env)?;
                    if self.settles(*logical, &old)? {
                        return Ok(old);
                    }
                    self.eval(value, env)?
                } else {
                    self.eval(value, env)?
                };
                self.put(place, value.clone(), env)?;
                value
            }
            Expr::Member { object, name } => {
                let object = self.eval(object, env)?;
                self.member(object, name)?
            }
            Expr::Optional(object, rest) => {
                let object = self.eval(object, env)?;
                if matches!(object, Value::Undefined | Value::Null) {
                    return Ok(Value::Undefined);
                }
                self.held.push(object);
                let answer = self.eval(rest, env);
                self.held.pop();
                answer?
            }
            Expr::Held => self.held.last().cloned().unwrap_or(Value::Undefined),
            Expr::Index(object, index) => {
                let object = self.eval(object, env)?;
                let index = self.eval(index, env)?;
                self.index(object, index)?
            }
            Expr::Call(callee, args) => {
                // `list.push(x)` is a call *on* the list, so the thing before
                // the dot is kept rather than thrown away after the lookup.
                if let Expr::Member { object, name } = &**callee {
                    let object = self.eval(object, env)?;
                    let args = self.arguments(args, env)?;
                    return self.invoke(object, name, args);
                }
                let callee = self.eval(callee, env)?;
                let args = self.arguments(args, env)?;
                self.call(callee, args)?
            }
            Expr::Function(func) => match func.name {
                Some(name) => {
                    let own = Env::new(Some(env.clone()), false);
                    let closure = self.closure(func, &own);
                    own.define(name, closure.clone());
                    closure
                }
                None => self.closure(func, env),
            },
            Expr::Spread(_) => return fail("`...` cannot be used here"),
            Expr::Seq(all) => {
                let mut last = Value::Undefined;
                for expr in all {
                    last = self.eval(expr, env)?;
                }
                last
            }
        })
    }

    fn arguments(&mut self, args: &[Expr], env: &Rc<Env>) -> Res<Vec<Value>> {
        let mut out = Vec::with_capacity(args.len());
        for arg in args {
            let Expr::Spread(list) = arg else {
                out.push(self.eval(arg, env)?);
                continue;
            };
            let list = self.eval(list, env)?;
            match self.plain(list)? {
                Value::Array(items) => out.extend(items.borrow().iter().cloned()),
                Value::Str(text) => out.extend(
                    text.chars()
                        .map(|c| Value::Str(Rc::from(c.to_string().as_str()))),
                ),
                _ => return fail("only a list can be spread"),
            }
            if out.len() > MAX_ITEMS {
                return fail("a list too long to hold");
            }
            self.spend(out.len())?;
        }
        Ok(out)
    }

    fn settles(&mut self, op: Logical, left: &Value) -> Res<bool> {
        Ok(match op {
            Logical::And => !self.truthy(left.clone())?,
            Logical::Or => self.truthy(left.clone())?,
            Logical::Coalesce => !matches!(left, Value::Undefined | Value::Null),
        })
    }

    fn place<'e>(&mut self, target: &'e Expr, env: &Rc<Env>) -> Res<Place<'e>> {
        Ok(match target {
            Expr::Ident(sym) => Place::Name(target, *sym),
            Expr::Member { object, name, .. } => Place::Field(self.eval(object, env)?, name),
            Expr::Index(object, index) => {
                let object = self.eval(object, env)?;
                let index = self.eval(index, env)?;
                Place::Item(object, self.plain(index)?)
            }
            _ => return fail("this cannot be assigned to"),
        })
    }

    fn read(&mut self, place: &Place, env: &Rc<Env>) -> Res<Value> {
        match place {
            Place::Name(name, _) => self.eval(name, env),
            Place::Field(object, name) => self.member(object.clone(), name),
            Place::Item(object, index) => self.index(object.clone(), index.clone()),
        }
    }

    fn put(&mut self, place: Place, value: Value, env: &Rc<Env>) -> Res<()> {
        match place {
            Place::Name(_, sym) => {
                if !env.set(sym, &value) {
                    self.root.define(sym, value);
                }
            }
            Place::Field(object, name) => self.set_field(object, name, value)?,
            Place::Item(object, index) => match (&object, &index) {
                (Value::Array(items), Value::Num(n)) if *n >= 0.0 => {
                    let i = *n as usize;
                    if i >= MAX_ITEMS {
                        return fail("a list too long to hold");
                    }
                    let grown = (i + 1).saturating_sub(items.borrow().len());
                    self.spend(grown)?;
                    let mut items = items.borrow_mut();
                    if i >= items.len() {
                        items.resize(i + 1, Value::Undefined);
                    }
                    if let Some(slot) = items.get_mut(i) {
                        *slot = value;
                    }
                }
                _ => {
                    let name = self.text(&index);
                    self.set_field(object, &name, value)?;
                }
            },
        }
        Ok(())
    }

    fn set_field(&mut self, object: Value, name: &str, value: Value) -> Res<()> {
        let Value::Object(fields) = object else {
            return fail(format!("'{name}' cannot be set on this"));
        };
        let mut fields = fields.borrow_mut();
        if let Some((_, slot)) = fields.iter_mut().find(|(k, _)| &**k == name) {
            *slot = value;
        } else if fields.len() >= MAX_ITEMS {
            return fail("an object too large to hold");
        } else {
            fields.push((Rc::from(name), value));
        }
        Ok(())
    }

    pub(super) fn call(&mut self, callee: Value, args: Vec<Value>) -> Res<Value> {
        match callee {
            Value::Func(closure) => {
                if self.calls >= MAX_CALL_DEPTH {
                    return fail("functions call each other too deeply");
                }
                self.calls += 1;
                let scope = Env::new(Some(closure.env.clone()), true);
                let mut args = args.into_iter();
                for param in &closure.func.params {
                    scope.define(*param, args.next().unwrap_or(Value::Undefined));
                }
                // What a function's own statements came to is not what the
                // expression came to.
                let last = std::mem::replace(&mut self.last, Value::Undefined);
                let func = closure.func.clone();
                let done = self.block(&func.body, &scope);
                self.last = last;
                self.calls -= 1;
                Ok(match done? {
                    Flow::Return(value) => value,
                    _ => Value::Undefined,
                })
            }
            Value::Bound(bound) => {
                let (on, name) = &*bound;
                self.method(on.clone(), name, args)
            }
            Value::Host(host) => self.call_host(host, args),
            _ => fail("this is not a function"),
        }
    }

    fn invoke(&mut self, object: Value, name: &str, args: Vec<Value>) -> Res<Value> {
        if let Value::Object(fields) = &object {
            let field = fields
                .borrow()
                .iter()
                .find(|(k, _)| &**k == name)
                .map(|(_, v)| v.clone());
            return match field {
                Some(field) => self.call(field, args),
                None => fail(format!("'{name}' is not a function")),
            };
        }
        self.method(object, name, args)
    }

    fn member(&mut self, object: Value, name: &Rc<str>) -> Res<Value> {
        Ok(match &object {
            Value::Undefined | Value::Null => {
                return fail(format!("'{name}' was read on something that is not there"))
            }
            Value::Array(items) if &**name == "length" => Value::Num(items.borrow().len() as f64),
            Value::Str(text) if &**name == "length" => {
                self.spend(text.len() / 64)?;
                Value::Num(text.chars().count() as f64)
            }
            Value::Object(fields) => fields
                .borrow()
                .iter()
                .find(|(k, _)| k == name)
                .map_or(Value::Undefined, |(_, v)| v.clone()),
            Value::Host(host) => match self.host_member(host, name)? {
                Some(value) => value,
                None => Value::Bound(Rc::new((object.clone(), name.clone()))),
            },
            Value::Func(_) | Value::Bound(_) => Value::Undefined,
            _ if !has_method(&object, name) => Value::Undefined,
            _ => Value::Bound(Rc::new((object.clone(), name.clone()))),
        })
    }

    fn index(&mut self, object: Value, index: Value) -> Res<Value> {
        let object = self.plain(object)?;
        let index = self.plain(index)?;
        Ok(match (&object, &index) {
            (Value::Array(items), Value::Num(n)) => {
                let items = items.borrow();
                if *n >= 0.0 && n.fract() == 0.0 {
                    items.get(*n as usize).cloned().unwrap_or(Value::Undefined)
                } else {
                    Value::Undefined
                }
            }
            (Value::Str(text), Value::Num(n)) if *n >= 0.0 => {
                self.spend(text.len() / 64)?;
                text.chars().nth(*n as usize).map_or(Value::Undefined, |c| {
                    Value::Str(Rc::from(c.to_string().as_str()))
                })
            }
            (Value::Undefined | Value::Null, _) => {
                return fail("an item was read on something that is not there")
            }
            _ => {
                let name: Rc<str> = Rc::from(self.text(&index).as_str());
                self.member(object, &name)?
            }
        })
    }

    /// A property stands for its value wherever a value is wanted, which is
    /// what lets `effect("Shake")("Seed") * 2` read as it does.
    pub(super) fn plain(&mut self, value: Value) -> Res<Value> {
        match value {
            Value::Host(Host::Prop(prop)) => self.prop_value(&prop),
            other => Ok(other),
        }
    }

    pub(super) fn number(&mut self, value: &Value) -> Res<f64> {
        Ok(match value {
            Value::Host(Host::Prop(prop)) => {
                let value = self.prop_value(prop)?;
                to_number(&value)
            }
            other => to_number(other),
        })
    }

    pub(super) fn truthy(&mut self, value: Value) -> Res<bool> {
        Ok(match self.plain(value)? {
            Value::Undefined | Value::Null => false,
            Value::Bool(b) => b,
            Value::Num(n) => n != 0.0 && !n.is_nan(),
            Value::Str(s) => !s.is_empty(),
            _ => true,
        })
    }

    /// A value as the words it prints as. Properties have been made plain by
    /// the caller.
    pub(super) fn text(&self, value: &Value) -> String {
        let mut out = String::new();
        write_text(value, 0, &mut out);
        out
    }

    pub(super) fn vector(&mut self, value: &Value) -> Res<Vec<f64>> {
        Ok(match self.plain(value.clone())? {
            Value::Array(items) => {
                let items = items.borrow().clone();
                let mut out = Vec::with_capacity(items.len());
                for item in &items {
                    out.push(self.number(item)?);
                }
                out
            }
            other => vec![to_number(&other)],
        })
    }

    /// A list of numbers as a value again: one number stays a number.
    pub(super) fn value_of(&mut self, numbers: &[f64], as_list: bool) -> Res<Value> {
        match numbers {
            [one] if !as_list => Ok(Value::Num(*one)),
            many => self.numbers(many),
        }
    }
}

/// A value as a number, the way JavaScript's arithmetic reads it. Properties
/// have been made plain by the caller.
pub(super) fn to_number(value: &Value) -> f64 {
    number_at(value, 0)
}

fn number_at(value: &Value, depth: u32) -> f64 {
    match value {
        Value::Num(n) => *n,
        Value::Bool(b) => f64::from(u8::from(*b)),
        Value::Null => 0.0,
        Value::Str(s) => {
            let s = s.trim();
            if s.is_empty() {
                0.0
            } else if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                u64::from_str_radix(hex, 16).map_or(f64::NAN, |n| n as f64)
            } else {
                let plain = s.trim_start_matches(['+', '-']);
                if plain != "Infinity" && plain.starts_with(char::is_alphabetic) {
                    return f64::NAN;
                }
                s.parse().unwrap_or(f64::NAN)
            }
        }
        Value::Array(items) if depth < MAX_LIST_DEPTH => match items.borrow().as_slice() {
            [] => 0.0,
            [one] => number_at(one, depth + 1),
            _ => f64::NAN,
        },
        _ => f64::NAN,
    }
}

/// [`Interp::text`], written into `out`. It stops once `out` is longer than
/// any text may be, so a list of lists of lists is not built in full first,
/// and a list past [`MAX_LIST_DEPTH`] reads as nothing, as one that holds
/// itself does in JavaScript.
fn write_text(value: &Value, depth: u32, out: &mut String) {
    if out.len() > MAX_TEXT_BYTES {
        return;
    }
    match value {
        Value::Undefined => out.push_str("undefined"),
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Num(n) => out.push_str(&number_text(*n)),
        Value::Str(s) => out.push_str(s),
        Value::Array(items) if depth < MAX_LIST_DEPTH => {
            for (i, item) in items.borrow().iter().enumerate() {
                if out.len() > MAX_TEXT_BYTES {
                    return;
                }
                if i > 0 {
                    out.push(',');
                }
                if !matches!(item, Value::Undefined | Value::Null) {
                    write_text(item, depth + 1, out);
                }
            }
        }
        Value::Array(_) => {}
        Value::Object(_) => out.push_str("[object Object]"),
        Value::Func(_) | Value::Bound(_) => out.push_str("function"),
        Value::Host(_) => out.push_str("[object]"),
    }
}

/// A number as the 32-bit whole number the bitwise operators work on.
fn to_int(n: f64) -> i32 {
    if n.is_finite() {
        // Wrapping, as JavaScript does, rather than Rust's saturating cast.
        n.trunc().rem_euclid(4_294_967_296.0) as u32 as i32
    } else {
        0
    }
}

/// A number as JavaScript prints it: a whole number has no `.0`.
pub(crate) fn number_text(n: f64) -> String {
    if n.is_nan() {
        "NaN".into()
    } else if n.is_infinite() {
        if n > 0.0 { "Infinity" } else { "-Infinity" }.into()
    } else if n == 0.0 {
        "0".into()
    } else if (1e-6..1e21).contains(&n.abs()) {
        format!("{n}")
    } else {
        let text = format!("{n:e}");
        if text.contains("e-") {
            text
        } else {
            text.replace('e', "e+")
        }
    }
}

pub(super) fn strict_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Undefined, Value::Undefined) | (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Num(x), Value::Num(y)) => x == y,
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => Rc::ptr_eq(x, y),
        (Value::Object(x), Value::Object(y)) => Rc::ptr_eq(x, y),
        (Value::Func(x), Value::Func(y)) => Rc::ptr_eq(x, y),
        _ => false,
    }
}

fn loose_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Undefined | Value::Null, Value::Undefined | Value::Null) => true,
        (Value::Undefined | Value::Null, _) | (_, Value::Undefined | Value::Null) => false,
        (Value::Num(_) | Value::Bool(_), Value::Num(_) | Value::Bool(_) | Value::Str(_))
        | (Value::Str(_), Value::Num(_) | Value::Bool(_)) => to_number(a) == to_number(b),
        _ => strict_equal(a, b),
    }
}
