use std::rc::Rc;

use super::interp::{fail, Interp, Res, Value};
use crate::mask::{BezierPath, Vertex};

const FIELDS: [&str; 4] = ["points", "inTangents", "outTangents", "closed"];

impl Interp<'_> {
    pub(super) fn create_path(&mut self, args: &[Value]) -> Res<Value> {
        let mut fields = Vec::with_capacity(FIELDS.len());
        for (i, name) in FIELDS.iter().enumerate() {
            let given = match args.get(i) {
                Some(value) => self.plain(value.clone())?,
                None if *name == "closed" => Value::Bool(true),
                None => self.array(Vec::new())?,
            };
            fields.push((Rc::from(*name), given));
        }
        Ok(self.object(fields))
    }

    pub(super) fn path_of(&mut self, value: Value) -> Res<BezierPath> {
        let Value::Object(fields) = self.plain(value)? else {
            return fail("not a path: a path row takes what createPath makes");
        };
        let field = |name: &str| {
            fields
                .borrow()
                .iter()
                .find(|(key, _)| &**key == name)
                .map_or(Value::Undefined, |(_, v)| v.clone())
        };
        let (points, ins, outs) = (field("points"), field("inTangents"), field("outTangents"));
        let points = self.pairs(&points)?;
        if points.len() < 2 {
            return fail("a path needs at least two points");
        }
        let ins = self.pairs(&ins)?;
        let outs = self.pairs(&outs)?;
        if [ins.len(), outs.len()]
            .iter()
            .any(|&n| n != 0 && n != points.len())
        {
            return fail("give one tangent per point or leave the list empty");
        }
        let closed = self.truthy(field("closed"))?;
        let at = |list: &[(f64, f64)], i: usize| list.get(i).copied().unwrap_or((0.0, 0.0));
        Ok(BezierPath {
            vertices: points
                .iter()
                .enumerate()
                .map(|(i, &pos)| Vertex {
                    pos,
                    tan_in: at(&ins, i),
                    tan_out: at(&outs, i),
                })
                .collect(),
            closed,
        })
    }

    fn pairs(&mut self, list: &Value) -> Res<Vec<(f64, f64)>> {
        let items = match list {
            Value::Undefined | Value::Null => return Ok(Vec::new()),
            Value::Array(items) => items.borrow().clone(),
            _ => return fail("a path's points are a list of [x, y]"),
        };
        self.spend(items.len())?;
        items
            .into_iter()
            .map(|item| {
                let Value::Array(pair) = self.plain(item)? else {
                    return fail("a path's points are a list of [x, y]");
                };
                let pair = pair.borrow();
                let [Value::Num(x), Value::Num(y), ..] = pair.as_slice() else {
                    return fail("a path's points are a list of [x, y]");
                };
                if !x.is_finite() || !y.is_finite() {
                    return fail("a path's coordinates must be finite");
                }
                Ok((*x, *y))
            })
            .collect()
    }
}
