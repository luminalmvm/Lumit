use super::*;

impl Interp<'_> {
    pub(super) fn unary(&mut self, op: Unary, value: Value) -> Res<Value> {
        let value = self.plain(value)?;
        Ok(match op {
            Unary::Not => Value::Bool(!self.truthy(value)?),
            Unary::Neg => match &value {
                Value::Array(_) => {
                    let numbers: Vec<f64> = self.vector(&value)?.iter().map(|n| -n).collect();
                    self.numbers(&numbers)?
                }
                other => Value::Num(-to_number(other)),
            },
            Unary::Plus => Value::Num(to_number(&value)),
            Unary::BitNot => Value::Num(f64::from(!to_int(to_number(&value)))),
            Unary::Void => Value::Undefined,
            Unary::TypeOf => Value::Str(Rc::from(match value {
                Value::Undefined => "undefined",
                Value::Bool(_) => "boolean",
                Value::Num(_) => "number",
                Value::Str(_) => "string",
                Value::Func(_) | Value::Bound(_) => "function",
                _ => "object",
            })),
        })
    }

    fn spread(
        &mut self,
        left: &Value,
        right: &Value,
        op: impl Fn(f64, f64) -> f64,
        pad: bool,
    ) -> Res<Value> {
        let lists = matches!(left, Value::Array(_)) || matches!(right, Value::Array(_));
        if !lists {
            return Ok(Value::Num(op(to_number(left), to_number(right))));
        }
        let a = self.vector(left)?;
        let b = self.vector(right)?;
        let scale_a = !matches!(left, Value::Array(_)) && !pad;
        let scale_b = !matches!(right, Value::Array(_)) && !pad;
        let len = a.len().max(b.len());
        let at = |list: &[f64], i: usize, scale: bool| {
            if scale {
                list.first().copied().unwrap_or(0.0)
            } else {
                list.get(i).copied().unwrap_or(0.0)
            }
        };
        let out: Vec<f64> = (0..len)
            .map(|i| op(at(&a, i, scale_a), at(&b, i, scale_b)))
            .collect();
        self.numbers(&out)
    }

    pub(in crate::expression::script) fn binary(
        &mut self,
        op: Binary,
        left: Value,
        right: Value,
    ) -> Res<Value> {
        let left = self.plain(left)?;
        let right = self.plain(right)?;
        let (a, b) = (&left, &right);
        Ok(match op {
            Binary::Add => {
                if matches!(a, Value::Str(_)) || matches!(b, Value::Str(_)) {
                    self.string(format!("{}{}", self.text(a), self.text(b)))?
                } else {
                    self.spread(a, b, |x, y| x + y, true)?
                }
            }
            Binary::Sub => self.spread(a, b, |x, y| x - y, true)?,
            Binary::Mul => self.spread(a, b, |x, y| x * y, false)?,
            Binary::Div => self.spread(a, b, |x, y| x / y, false)?,
            Binary::Rem => Value::Num(to_number(a) % to_number(b)),
            Binary::Pow => Value::Num(to_number(a).powf(to_number(b))),
            Binary::Eq => Value::Bool(loose_equal(a, b)),
            Binary::Ne => Value::Bool(!loose_equal(a, b)),
            Binary::StrictEq => Value::Bool(strict_equal(a, b)),
            Binary::StrictNe => Value::Bool(!strict_equal(a, b)),
            Binary::Lt | Binary::Le | Binary::Gt | Binary::Ge => {
                let order = match (a, b) {
                    (Value::Str(x), Value::Str(y)) => Some(x.cmp(y)),
                    _ => to_number(a).partial_cmp(&to_number(b)),
                };
                Value::Bool(order.is_some_and(|order| match op {
                    Binary::Lt => order.is_lt(),
                    Binary::Le => order.is_le(),
                    Binary::Gt => order.is_gt(),
                    _ => order.is_ge(),
                }))
            }
            Binary::BitAnd => Value::Num(f64::from(to_int(to_number(a)) & to_int(to_number(b)))),
            Binary::BitOr => Value::Num(f64::from(to_int(to_number(a)) | to_int(to_number(b)))),
            Binary::BitXor => Value::Num(f64::from(to_int(to_number(a)) ^ to_int(to_number(b)))),
            Binary::Shl => Value::Num(f64::from(
                to_int(to_number(a)).wrapping_shl(to_int(to_number(b)) as u32 & 31),
            )),
            Binary::Shr => Value::Num(f64::from(
                to_int(to_number(a)).wrapping_shr(to_int(to_number(b)) as u32 & 31),
            )),
            Binary::UShr => Value::Num(f64::from(
                (to_int(to_number(a)) as u32).wrapping_shr(to_int(to_number(b)) as u32 & 31),
            )),
        })
    }

    pub(in crate::expression::script) fn method(
        &mut self,
        on: Value,
        name: &str,
        args: Vec<Value>,
    ) -> Res<Value> {
        match on {
            Value::Host(host) => self.host_method(host, name, args),
            Value::Array(items) => self.array_method(&items, name, args),
            Value::Str(text) => self.text_method(&text, name, args),
            Value::Num(n) => match name {
                "toFixed" => {
                    let digits = match args.first() {
                        Some(digits) => self.number(digits)?.clamp(0.0, 20.0) as usize,
                        None => 0,
                    };
                    self.string(fixed_text(n, digits))
                }
                "toString" => {
                    let radix = to_int(self.arg(&args, 0)?);
                    self.string(match radix {
                        2..=9 | 11..=36 if n.is_finite() => radix_text(n, radix as u32),
                        _ => number_text(n),
                    })
                }
                _ => fail(format!("a number has no '{name}'")),
            },
            _ => fail(format!("'{name}' is not a function")),
        }
    }

    pub(in crate::expression::script) fn arg(&mut self, args: &[Value], i: usize) -> Res<f64> {
        match args.get(i) {
            Some(value) => self.number(value),
            None => Ok(f64::NAN),
        }
    }

    pub(in crate::expression::script) fn math(&mut self, name: &str, args: &[Value]) -> Res<Value> {
        let x = self.arg(args, 0)?;
        Ok(Value::Num(match name {
            "abs" => x.abs(),
            "acos" => x.acos(),
            "asin" => x.asin(),
            "atan" => x.atan(),
            "atan2" => x.atan2(self.arg(args, 1)?),
            "cbrt" => x.cbrt(),
            "ceil" => x.ceil(),
            "cos" => x.cos(),
            "exp" => x.exp(),
            "floor" => x.floor(),
            "log" => x.ln(),
            "log2" => x.log2(),
            "log10" => x.log10(),
            "pow" => x.powf(self.arg(args, 1)?),

            "round" => (x + 0.5).floor(),
            "sign" => {
                if x > 0.0 {
                    1.0
                } else if x < 0.0 {
                    -1.0
                } else {
                    x
                }
            }
            "sin" => x.sin(),
            "sqrt" => x.sqrt(),
            "tan" => x.tan(),
            "trunc" => x.trunc(),
            "random" => self.ae.random(),
            "hypot" | "max" | "min" => {
                let mut numbers = Vec::with_capacity(args.len());
                for arg in args {
                    numbers.push(self.number(arg)?);
                }
                match name {
                    "hypot" => numbers.iter().map(|n| n * n).sum::<f64>().sqrt(),
                    _ if numbers.iter().any(|n| n.is_nan()) => f64::NAN,
                    "max" => numbers.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                    _ => numbers.iter().copied().fold(f64::INFINITY, f64::min),
                }
            }
            _ => return fail(format!("Math has no '{name}'")),
        }))
    }

    fn array_method(
        &mut self,
        items: &Rc<RefCell<Vec<Value>>>,
        name: &str,
        args: Vec<Value>,
    ) -> Res<Value> {
        let list = || items.borrow().clone();
        if !matches!(name, "push" | "pop") {
            self.spend(items.borrow().len() / 8)?;
        }
        let first = args.first().cloned().unwrap_or(Value::Undefined);
        Ok(match name {
            "push" => {
                let mut items = items.borrow_mut();
                if items.len() + args.len() > MAX_ITEMS {
                    return fail("a list too long to hold");
                }
                items.extend(args);
                Value::Num(items.len() as f64)
            }
            "pop" => items.borrow_mut().pop().unwrap_or(Value::Undefined),
            "shift" => {
                let mut items = items.borrow_mut();
                if items.is_empty() {
                    Value::Undefined
                } else {
                    items.remove(0)
                }
            }
            "unshift" => {
                let mut items = items.borrow_mut();
                if items.len() + args.len() > MAX_ITEMS {
                    return fail("a list too long to hold");
                }
                items.splice(0..0, args);
                Value::Num(items.len() as f64)
            }
            "slice" => {
                let list = list();
                let (from, to) = self.range(&args, list.len())?;
                self.array(list.get(from..to).unwrap_or_default().to_vec())?
            }
            "concat" => {
                let mut out = list();
                for arg in args {
                    match self.plain(arg)? {
                        Value::Array(more) => out.extend(more.borrow().iter().cloned()),
                        other => out.push(other),
                    }
                }
                self.array(out)?
            }
            "indexOf" | "includes" => {
                let first = self.plain(first)?;
                let list = list();
                let (from, _) = self.range(args.get(1..2).unwrap_or_default(), list.len())?;
                let at = list
                    .iter()
                    .skip(from)
                    .position(|item| strict_equal(item, &first))
                    .map(|i| i + from);
                if name == "includes" {
                    Value::Bool(at.is_some())
                } else {
                    Value::Num(at.map_or(-1.0, |i| i as f64))
                }
            }
            "lastIndexOf" => {
                let first = self.plain(first)?;
                let at = list().iter().rposition(|item| strict_equal(item, &first));
                Value::Num(at.map_or(-1.0, |i| i as f64))
            }
            "join" => {
                let glue = match &first {
                    Value::Undefined => ",".to_string(),
                    other => self.text(other),
                };
                let mut parts = Vec::new();
                for item in list() {
                    let item = self.plain(item)?;
                    parts.push(match item {
                        Value::Undefined | Value::Null => String::new(),
                        other => self.text(&other),
                    });
                }
                self.string(parts.join(&glue))?
            }
            "reverse" => {
                items.borrow_mut().reverse();
                Value::Array(items.clone())
            }
            "map" | "filter" | "forEach" | "some" | "every" | "find" | "findIndex" => {
                let mut mapped = Vec::new();
                for (i, item) in list().into_iter().enumerate() {
                    self.step()?;
                    let answer = self.call(
                        first.clone(),
                        vec![
                            item.clone(),
                            Value::Num(i as f64),
                            Value::Array(items.clone()),
                        ],
                    )?;
                    match name {
                        "map" => mapped.push(answer),
                        "forEach" => {}
                        _ => {
                            let hit = self.truthy(answer)?;
                            match name {
                                "filter" if hit => mapped.push(item),
                                "some" if hit => return Ok(Value::Bool(true)),
                                "every" if !hit => return Ok(Value::Bool(false)),
                                "find" if hit => return Ok(item),
                                "findIndex" if hit => return Ok(Value::Num(i as f64)),
                                _ => {}
                            }
                        }
                    }
                }
                match name {
                    "map" | "filter" => self.array(mapped)?,
                    "some" => Value::Bool(false),
                    "every" => Value::Bool(true),
                    "findIndex" => Value::Num(-1.0),
                    _ => Value::Undefined,
                }
            }
            "reduce" => {
                let mut list = list().into_iter().enumerate();
                let mut total = match args.get(1) {
                    Some(start) => start.clone(),
                    None => match list.next() {
                        Some((_, item)) => item,
                        None => return fail("an empty list reduces to nothing"),
                    },
                };
                for (i, item) in list {
                    self.step()?;
                    total = self.call(first.clone(), vec![total, item, Value::Num(i as f64)])?;
                }
                total
            }
            "sort" => {
                let mut list = list();
                for i in 1..list.len() {
                    let mut j = i;
                    while j > 0 {
                        self.step()?;
                        let (Some(a), Some(b)) = (list.get(j - 1).cloned(), list.get(j).cloned())
                        else {
                            break;
                        };
                        let after = match &first {
                            Value::Undefined => self.text(&a) > self.text(&b),
                            compare => {
                                let order = self.call(compare.clone(), vec![a, b])?;
                                self.number(&order)? > 0.0
                            }
                        };
                        if !after {
                            break;
                        }
                        list.swap(j - 1, j);
                        j -= 1;
                    }
                }
                *items.borrow_mut() = list;
                Value::Array(items.clone())
            }
            "toString" => {
                let items = Value::Array(items.clone());
                self.string(self.text(&items))?
            }
            _ => return fail(format!("a list has no '{name}'")),
        })
    }

    fn range(&mut self, args: &[Value], len: usize) -> Res<(usize, usize)> {
        let mut at = |i: usize, missing: f64| -> Res<usize> {
            let n = match args.get(i) {
                None | Some(Value::Undefined) => missing,
                Some(value) => self.number(value)?,
            };
            let n = n.trunc();
            let n = if n < 0.0 { n + len as f64 } else { n };
            Ok(n.clamp(0.0, len as f64) as usize)
        };
        let from = at(0, 0.0)?;
        let to = at(1, len as f64)?;
        Ok((from, to.max(from)))
    }

    fn text_method(&mut self, text: &Rc<str>, name: &str, args: Vec<Value>) -> Res<Value> {
        let first = match args.first() {
            Some(first) => {
                let first = self.plain(first.clone())?;
                Some(self.text(&first))
            }
            None => None,
        };
        let needle = first.clone().unwrap_or_default();
        self.spend(text.len() / 64)?;
        let chars: Vec<char> = text.chars().collect();
        let char_index = |byte: Option<usize>| {
            byte.map_or(-1.0, |byte| {
                text.get(..byte).map_or(0, |s| s.chars().count()) as f64
            })
        };
        let from = match args.get(1) {
            Some(from) if matches!(name, "indexOf" | "includes" | "startsWith" | "endsWith") => {
                Some(self.number(from)?).filter(|n| !n.is_nan())
            }
            _ => None,
        }
        .map(|n| n.clamp(0.0, chars.len() as f64) as usize);
        let byte = |i: usize| chars.iter().take(i).map(|c| c.len_utf8()).sum::<usize>();
        let start = byte(from.unwrap_or(0));
        let rest = text.get(start..).unwrap_or_default();
        Ok(match name {
            "toUpperCase" => self.string(text.to_uppercase())?,
            "toLowerCase" => self.string(text.to_lowercase())?,
            "trim" => self.string(text.trim().to_string())?,
            "toString" => Value::Str(text.clone()),
            "indexOf" => Value::Num(char_index(rest.find(&needle).map(|i| i + start))),
            "lastIndexOf" => Value::Num(char_index(text.rfind(&needle))),
            "includes" => Value::Bool(rest.contains(&needle)),
            "startsWith" => Value::Bool(rest.starts_with(&needle)),
            "endsWith" => {
                let end = byte(from.unwrap_or(chars.len()));
                Value::Bool(text.get(..end).unwrap_or_default().ends_with(&needle))
            }
            "charAt" => {
                let i = self.arg(&args, 0)?;
                let c = if i <= -1.0 {
                    None
                } else {
                    chars.get(i as usize)
                };
                self.string(c.map(char::to_string).unwrap_or_default())?
            }
            "charCodeAt" => {
                let i = self.arg(&args, 0)?;
                let c = if i <= -1.0 {
                    None
                } else {
                    chars.get(i as usize)
                };
                Value::Num(c.map_or(f64::NAN, |c| f64::from(u32::from(*c))))
            }
            "slice" => {
                let (from, to) = self.range(&args, chars.len())?;
                self.string(chars.get(from..to).unwrap_or_default().iter().collect())?
            }
            "substring" => {
                let end = chars.len() as f64;
                let a = self.arg(&args, 0)?.clamp(0.0, end) as usize;
                let b = match args.get(1) {
                    None | Some(Value::Undefined) => chars.len(),
                    Some(b) => self.number(b)?.clamp(0.0, end) as usize,
                };
                let (from, to) = (a.min(b), a.max(b));
                self.string(chars.get(from..to).unwrap_or_default().iter().collect())?
            }
            "substr" => {
                let (from, _) = self.range(&args, chars.len())?;
                let count = match args.get(1) {
                    Some(count) => self.number(count)?.max(0.0) as usize,
                    None => chars.len(),
                };
                self.string(chars.iter().skip(from).take(count).collect())?
            }
            "split" => {
                let limit = match args.get(1) {
                    None | Some(Value::Undefined) => MAX_ITEMS + 1,
                    Some(limit) => self.number(limit)?.max(0.0) as usize,
                };
                let mut parts: Vec<Value> = match &first {
                    None => vec![Value::Str(text.clone())],
                    Some(glue) if glue.is_empty() => chars
                        .iter()
                        .map(|c| Value::Str(Rc::from(c.to_string().as_str())))
                        .collect(),
                    Some(glue) => text
                        .split(glue.as_str())
                        .map(|part| Value::Str(Rc::from(part)))
                        .collect(),
                };
                parts.truncate(limit);
                self.array(parts)?
            }
            "replace" => {
                let with = match args.get(1) {
                    Some(with) => {
                        let with = self.plain(with.clone())?;
                        self.text(&with)
                    }
                    None => "undefined".into(),
                };
                self.string(text.replacen(&needle, &with, 1))?
            }
            "repeat" => {
                let count = self.arg(&args, 0)?.max(0.0) as usize;
                if text.len().saturating_mul(count) > MAX_TEXT_BYTES {
                    return fail("text too long to hold");
                }
                self.string(text.repeat(count))?
            }
            "padStart" | "padEnd" => {
                let width = self.arg(&args, 0)?.clamp(0.0, 4096.0) as usize;
                let fill = match args.get(1) {
                    Some(fill) => {
                        let fill = self.plain(fill.clone())?;
                        self.text(&fill)
                    }
                    None => " ".into(),
                };
                let missing = width.saturating_sub(chars.len());
                let pad: String = fill.chars().cycle().take(missing).collect();
                if fill.is_empty() {
                    Value::Str(text.clone())
                } else if name == "padStart" {
                    self.string(format!("{pad}{text}"))?
                } else {
                    self.string(format!("{text}{pad}"))?
                }
            }
            _ => return fail(format!("text has no '{name}'")),
        })
    }
}

pub(in super::super) fn parse_int(text: &str, radix: f64) -> f64 {
    let (sign, text) = match text.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, text.strip_prefix('+').unwrap_or(text)),
    };
    let hex = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"));
    let (radix, text) = match (to_int(radix), hex) {
        (0 | 16, Some(hex)) => (16, hex),
        (0, None) => (10, text),
        (radix @ 2..=36, _) => (radix as u32, text),
        _ => return f64::NAN,
    };
    text.chars()
        .map_while(|c| c.to_digit(radix))
        .fold(None, |n: Option<f64>, digit| {
            Some(n.unwrap_or(0.0) * f64::from(radix) + f64::from(digit))
        })
        .map_or(f64::NAN, |n| sign * n)
}

fn radix_text(n: f64, radix: u32) -> String {
    let digit = |d: f64| char::from_digit(d as u32, radix).unwrap_or('0');
    let base = f64::from(radix);
    let (mut whole, mut part) = (n.abs().trunc(), n.abs().fract());
    let mut out = Vec::new();
    while whole >= 1.0 || out.is_empty() {
        out.push(digit(whole % base));
        whole = (whole / base).trunc();
    }
    if n < 0.0 {
        out.push('-');
    }
    out.reverse();
    if part > 0.0 {
        out.push('.');
    }
    for _ in 0..52 {
        if part <= 0.0 {
            break;
        }
        part *= base;
        out.push(digit(part.trunc()));
        part = part.fract();
    }
    out.into_iter().collect()
}

fn fixed_text(n: f64, digits: usize) -> String {
    if !n.is_finite() || n.abs() >= 1e21 {
        return number_text(n);
    }
    let n = if n == 0.0 { 0.0 } else { n };
    let by = 10f64.powi(digits as i32);
    let scaled = n * by;
    if scaled.fract().abs() == 0.5 && n.mul_add(by, -scaled) == 0.0 {
        let away = (scaled.trunc() + scaled.signum()) / by;
        return format!("{away:.digits$}");
    }
    format!("{n:.digits$}")
}
