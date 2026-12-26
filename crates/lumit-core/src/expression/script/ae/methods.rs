use super::*;
use crate::expression::space::{self, Way};

impl Interp<'_> {
    pub(super) fn source_rect(&mut self, comp: Uuid, layer: Uuid, args: &[Value]) -> Res<Value> {
        let t = match self.arg(args, 0)? {
            t if t.is_finite() => t,
            _ => self.ae.time,
        };
        budget::external();
        let t = self.ae.on_clock(comp, layer, t);
        let context = self.ae.context;
        let [left, top, right, bottom] = context
            .document
            .comp(comp)
            .zip(self.ae.layer(comp, layer))
            .and_then(|(c, l)| {
                crate::fx::drivers::measure::layer_rect(&context.document, c, l, t, context)
            })
            .unwrap_or([0.0; 4]);
        Ok(self.object(vec![
            (Rc::from("top"), Value::Num(top)),
            (Rc::from("left"), Value::Num(left)),
            (Rc::from("width"), Value::Num(right - left)),
            (Rc::from("height"), Value::Num(bottom - top)),
        ]))
    }

    pub(super) fn convert(
        &mut self,
        comp: Uuid,
        layer: Uuid,
        name: &str,
        args: &[Value],
    ) -> Res<Value> {
        let Some(point) = args.first() else {
            return fail(format!("'{name}' needs a point"));
        };
        let point = self.vector(point)?;
        let t = match self.arg(args, 1)? {
            t if t.is_finite() => t,
            _ => self.ae.time,
        };
        let at = |i: usize| point.get(i).copied().unwrap_or(0.0);
        let p = (at(0), at(1), at(2));
        let ae = &self.ae;
        let (Some(found_comp), Some(found)) = (ae.comp(comp), ae.layer(comp, layer)) else {
            return fail("a layer that is no longer there");
        };

        let clocks = crate::group::retime::GroupClocks::new(found_comp);
        let at = |l: &Layer| clocks.comp_time_from(ae.context.layer, l.id, t);
        let last = super::LastRun::default();
        let read = |l: &Layer, property: &Property| ae.sample(&last, comp, l, property, at(l));
        budget::external();
        let space = space::space(&ae.context.document, found_comp, found, &at, &read);

        self.spend(space.cost as usize * 9)?;
        let way = match name {
            "toComp" => Way::ToComp,
            "fromComp" => Way::FromComp,
            "toWorld" => Way::ToWorld,
            "fromWorld" => Way::FromWorld,
            "toCompVec" => Way::ToCompVec,
            "fromCompVec" => Way::FromCompVec,
            "toWorldVec" => Way::ToWorldVec,
            "fromWorldVec" => Way::FromWorldVec,
            _ => Way::FromCompToSurface,
        };
        match space.carry(way, p, point.len()) {
            Some(out) => self.numbers(&out),
            None => fail("a layer scaled to nothing or seen edge on has no way back"),
        }
    }

    pub(super) fn prop_method(&mut self, prop: &PropRef, name: &str, args: &[Value]) -> Res<Value> {
        match name {
            "valueAtTime" => {
                let t = self.arg(args, 0)?;
                self.prop_value_at(prop, t)
            }
            "velocityAtTime" | "speedAtTime" => {
                let t = self.arg(args, 0)?;
                self.velocity(prop, t, name == "speedAtTime")
            }
            "key" | "nearestKey" => {
                let keys = self.ae.keys(prop);
                let mut n = self.arg(args, 0)?;
                if name == "nearestKey" {
                    n = self.ae.own_time(prop, n);
                }
                let i = if name == "key" {
                    if n >= 1.0 && n.fract() == 0.0 {
                        Some(n as usize - 1)
                    } else {
                        None
                    }
                } else {
                    keys.iter()
                        .enumerate()
                        .min_by(|a, b| (a.1 - n).abs().total_cmp(&(b.1 - n).abs()))
                        .map(|(i, _)| i)
                };
                let Some((i, at)) = i.and_then(|i| keys.get(i).map(|at| (i, *at))) else {
                    return fail("there is no such keyframe");
                };
                let numbers = self.ae.read_on_clock(prop, at)?;
                let value = self.value_of(&numbers, false)?;
                Ok(self.object(vec![
                    (Rc::from("time"), Value::Num(at)),
                    (Rc::from("value"), value),
                    (Rc::from("index"), Value::Num(i as f64 + 1.0)),
                ]))
            }
            "wiggle" | "temporalWiggle" => self.wiggle(prop, args),
            "loopIn" | "loopOut" | "loopInDuration" | "loopOutDuration" => {
                self.looped(prop, name, args)
            }
            "smooth" => self.smoothed(prop, args),
            _ => {
                let value = self.prop_value(prop)?;
                self.method(value, name, args.to_vec())
            }
        }
    }

    fn wiggle(&mut self, prop: &PropRef, args: &[Value]) -> Res<Value> {
        let or = |n: f64, missing: f64| if n.is_nan() { missing } else { n };
        let freq = or(self.arg(args, 0)?, 0.0);
        let amp = or(self.arg(args, 1)?, 0.0);
        let octaves = or(self.arg(args, 2)?, 1.0).clamp(1.0, 8.0) as u32;
        let mult = or(self.arg(args, 3)?, 0.5);
        let t = or(self.arg(args, 4)?, self.ae.time);
        let base = self.ae.read(prop, t)?;
        let seed = (mix(self.ae.seed ^ self.ae.salt(prop)) >> 32) as u32;
        let out: Vec<f64> = base
            .iter()
            .enumerate()
            .map(|(axis, value)| {
                let mut sum = 0.0;
                let (mut weight, mut rate) = (1.0, freq);
                for octave in 0..octaves {
                    sum += weight * wander(seed, axis as u32 * 16 + octave, t * rate);
                    weight *= mult;
                    rate *= 2.0;
                }
                value + amp * sum
            })
            .collect();
        self.value_of(&out, false)
    }

    fn smoothed(&mut self, prop: &PropRef, args: &[Value]) -> Res<Value> {
        let or = |n: f64, missing: f64| if n.is_nan() { missing } else { n };
        let width = or(self.arg(args, 0)?, 0.2);
        let samples = or(self.arg(args, 1)?, 5.0).clamp(1.0, 100.0) as u32;
        let t = or(self.arg(args, 2)?, self.ae.time);
        let mut sum: Vec<f64> = Vec::new();
        for i in 0..samples {
            let at = match samples {
                1 => t,
                n => t - width / 2.0 + width * f64::from(i) / f64::from(n - 1),
            };
            let value = self.ae.read(prop, at)?;
            if sum.is_empty() {
                sum = value;
            } else {
                sum.iter_mut().zip(value).for_each(|(s, v)| *s += v);
            }
        }
        let mean: Vec<f64> = sum.iter().map(|s| s / f64::from(samples)).collect();
        self.value_of(&mean, false)
    }

    fn looped(&mut self, prop: &PropRef, name: &str, args: &[Value]) -> Res<Value> {
        let kind = match args.first() {
            Some(kind) => {
                let kind = self.plain(kind.clone())?;
                self.text(&kind)
            }
            None => "cycle".into(),
        };
        let n = match args.get(1) {
            Some(n) => self.number(n)?.max(0.0),
            None => 0.0,
        };
        let keys = self.ae.keys(prop);
        let t = self.ae.own_time(prop, self.ae.time);
        let (Some(first), Some(last)) = (keys.first().copied(), keys.last().copied()) else {
            return self.prop_value(prop);
        };
        let out = name.starts_with("loopOut");
        if keys.len() < 2 || (out && t <= last) || (!out && t >= first) {
            return self.prop_value(prop);
        }
        let by_count = |from_end: bool| {
            let k = n as usize;
            if k == 0 || k >= keys.len() {
                None
            } else if from_end {
                keys.get(keys.len() - 1 - k).copied()
            } else {
                keys.get(k).copied()
            }
        };
        let (a, b) = match (out, name.ends_with("Duration")) {
            (true, true) if n > 0.0 => ((last - n).max(first), last),
            (false, true) if n > 0.0 => (first, (first + n).min(last)),
            (true, false) => (by_count(true).unwrap_or(first), last),
            (false, false) => (first, by_count(false).unwrap_or(last)),
            _ => (first, last),
        };
        let span = b - a;
        if span <= 0.0 {
            return self.prop_value(prop);
        }
        let over = if out { t - b } else { a - t };
        let laps = (over / span + 1e-9).floor();
        let phase = (over - laps * span).max(0.0);
        let (forwards, mirrored) = if out {
            (a + phase, b - phase)
        } else {
            (b - phase, a + phase)
        };
        let numbers = match kind.as_str() {
            "cycle" => self.ae.read_on_clock(prop, forwards)?,
            "pingpong" => {
                let back = (laps as i64) % 2 == 0;
                self.ae
                    .read_on_clock(prop, if back { mirrored } else { forwards })?
            }
            "offset" => {
                let start = self.ae.read_on_clock(prop, a)?;
                let end = self.ae.read_on_clock(prop, b)?;
                let turns = (laps + 1.0) * if out { 1.0 } else { -1.0 };
                self.ae
                    .read_on_clock(prop, forwards)?
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        let step = end.get(i).unwrap_or(&0.0) - start.get(i).unwrap_or(&0.0);
                        v + step * turns
                    })
                    .collect()
            }
            "continue" => {
                const STEP: f64 = 0.001;
                let (edge, inside, run) = if out {
                    (b, b - STEP, t - b)
                } else {
                    (a, a + STEP, t - a)
                };
                let at_edge = self.ae.read_on_clock(prop, edge)?;
                let near = self.ae.read_on_clock(prop, inside)?;
                at_edge
                    .iter()
                    .zip(&near)
                    .map(|(e, n)| e + (e - n) / (edge - inside) * run)
                    .collect()
            }
            other => return fail(format!("'{other}' is not a way to loop")),
        };
        self.value_of(&numbers, false)
    }

    pub(super) fn blend(&mut self, args: &[Value], curve: fn(f64) -> f64) -> Res<Value> {
        let t = self.arg(args, 0)?;
        let (lo, hi, from, to) = if args.len() >= 5 {
            (
                self.arg(args, 1)?,
                self.arg(args, 2)?,
                args.get(3),
                args.get(4),
            )
        } else {
            (0.0, 1.0, args.get(1), args.get(2))
        };
        let (Some(from), Some(to)) = (from, to) else {
            return fail("a blend needs two values to run between");
        };
        let u = if hi == lo {
            f64::from(u8::from(t >= hi))
        } else {
            ((t - lo) / (hi - lo)).clamp(0.0, 1.0)
        };
        let u = curve(u);
        let (from, to) = (self.plain(from.clone())?, self.plain(to.clone())?);
        let list = matches!(from, Value::Array(_)) || matches!(to, Value::Array(_));
        let (a, b) = (self.vector(&from)?, self.vector(&to)?);
        let out: Vec<f64> = (0..a.len().max(b.len()))
            .map(|i| {
                let (a, b) = (a.get(i).unwrap_or(&0.0), b.get(i).unwrap_or(&0.0));
                a + (b - a) * u
            })
            .collect();
        self.value_of(&out, list)
    }

    pub(super) fn draw(&mut self, args: &[Value], bell: bool) -> Res<Value> {
        let (lo, hi) = match args {
            [] => (Value::Num(0.0), Value::Num(1.0)),
            [hi] => (Value::Num(0.0), self.plain(hi.clone())?),
            [lo, hi, ..] => (self.plain(lo.clone())?, self.plain(hi.clone())?),
        };
        let list = matches!(lo, Value::Array(_)) || matches!(hi, Value::Array(_));
        let (lo, hi) = (self.vector(&lo)?, self.vector(&hi)?);
        let out: Vec<f64> = (0..lo.len().max(hi.len()))
            .map(|i| {
                let (lo, hi) = (lo.get(i).unwrap_or(&0.0), hi.get(i).unwrap_or(&0.0));
                let u = if bell {
                    let (a, b) = (self.ae.random().max(1e-12), self.ae.random());
                    0.5 + 0.3 * (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
                } else {
                    self.ae.random()
                };
                lo + (hi - lo) * u
            })
            .collect();
        self.value_of(&out, list)
    }

    pub(super) fn comp_fps(&self) -> f64 {
        self.ae
            .context
            .comp
            .and_then(|id| self.ae.comp(id))
            .map_or(30.0, |comp| comp.frame_rate.fps())
    }

    pub(super) fn global_function(&mut self, name: &str, args: &[Value]) -> Res<Value> {
        let first = match args.first() {
            Some(first) => self.plain(first.clone())?,
            None => Value::Undefined,
        };
        let second = args.get(1).cloned().unwrap_or(Value::Undefined);
        Ok(match name {
            "wiggle" | "valueAtTime" | "velocityAtTime" | "speedAtTime" | "loopIn" | "loopOut"
            | "loopInDuration" | "loopOutDuration" | "key" | "nearestKey" => {
                return self.prop_method(&PropRef::Own, name, args)
            }
            "createPath" => return self.create_path(args),
            "seedRandom" => {
                let seed = to_number(&first);
                self.ae.seed = mix(self.ae.own_seed() ^ mix(seed.to_bits()));
                self.ae.timeless = self.truthy(second)?;
                self.ae.draws = 0;
                Value::Undefined
            }
            "random" => self.draw(args, false)?,
            "gaussRandom" => self.draw(args, true)?,
            "noise" => {
                let at = self.vector(&first)?;
                let axis = |i: usize| at.get(i).copied().unwrap_or(0.0) as f32;
                Value::Num(f64::from(noise::perlin3(
                    0,
                    0,
                    axis(0),
                    axis(1),
                    axis(2),
                    0,
                )))
            }
            "linear" => self.blend(args, |u| u)?,
            "ease" => self.blend(args, smooth)?,
            "easeIn" => self.blend(args, ease_in)?,
            "easeOut" => self.blend(args, ease_out)?,
            "clamp" => {
                let list = matches!(first, Value::Array(_));
                let value = self.vector(&first)?;
                let lo = self.vector(&second)?;
                let hi = match args.get(2) {
                    Some(hi) => self.vector(hi)?,
                    None => vec![f64::NAN],
                };
                let pick = |list: &[f64], i: usize| {
                    list.get(i).or(list.last()).copied().unwrap_or(f64::NAN)
                };
                let out: Vec<f64> = value
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        let (a, b) = (pick(&lo, i), pick(&hi, i));
                        v.max(a.min(b)).min(a.max(b))
                    })
                    .collect();
                self.value_of(&out, list)?
            }
            "length" => {
                let a = self.vector(&first)?;
                let b = match args.get(1) {
                    Some(b) => self.vector(b)?,
                    None => Vec::new(),
                };
                let sum: f64 = (0..a.len().max(b.len()))
                    .map(|i| {
                        let d = a.get(i).unwrap_or(&0.0) - b.get(i).unwrap_or(&0.0);
                        d * d
                    })
                    .sum();
                Value::Num(sum.sqrt())
            }
            "add" => self.binary(Binary::Add, first, second)?,
            "sub" => self.binary(Binary::Sub, first, second)?,
            "mul" => self.binary(Binary::Mul, first, second)?,
            "div" => self.binary(Binary::Div, first, second)?,
            "normalize" => {
                let v = self.vector(&first)?;
                let len = v.iter().map(|n| n * n).sum::<f64>().sqrt();
                let out: Vec<f64> = v.iter().map(|n| n / len).collect();
                self.value_of(&out, true)?
            }
            "dot" => {
                let (a, b) = (self.vector(&first)?, self.vector(&second)?);
                Value::Num(a.iter().zip(&b).map(|(a, b)| a * b).sum())
            }
            "cross" => {
                let (a, b) = (self.vector(&first)?, self.vector(&second)?);
                let at = |v: &[f64], i: usize| v.get(i).copied().unwrap_or(0.0);
                self.numbers(&[
                    at(&a, 1) * at(&b, 2) - at(&a, 2) * at(&b, 1),
                    at(&a, 2) * at(&b, 0) - at(&a, 0) * at(&b, 2),
                    at(&a, 0) * at(&b, 1) - at(&a, 1) * at(&b, 0),
                ])?
            }
            "lookAt" => {
                let (a, b) = (self.vector(&first)?, self.vector(&second)?);
                let at = |v: &[f64], i: usize| v.get(i).copied().unwrap_or(0.0);
                let (x, y, z) = crate::camera::look_at_orientation(
                    (at(&a, 0), at(&a, 1), at(&a, 2)),
                    (at(&b, 0), at(&b, 1), at(&b, 2)),
                );
                self.numbers(&[x, y, z])?
            }
            "degreesToRadians" => Value::Num(to_number(&first).to_radians()),
            "radiansToDegrees" => Value::Num(to_number(&first).to_degrees()),
            "timeToFrames" => {
                let t = match &first {
                    Value::Undefined => self.ae.time,
                    other => to_number(other),
                };
                let fps = match &second {
                    Value::Undefined => self.comp_fps(),
                    other => self.number(other)?,
                };

                Value::Num((t * crate::time::FrameRate::typed(fps) + 1e-6).floor())
            }
            "framesToTime" => {
                let fps = match &second {
                    Value::Undefined => self.comp_fps(),
                    other => self.number(other)?,
                };
                Value::Num(to_number(&first) / fps)
            }
            "posterizeTime" => {
                let fps = crate::time::FrameRate::typed(to_number(&first));
                if fps > 0.0 {
                    self.ae.time = crate::time::on_grid(
                        (self.ae.context.comp_time * fps + 1e-6).floor() / fps,
                    );
                }
                Value::Num(self.ae.time)
            }
            "comp" => {
                let wanted = self.text(&first);
                let found = self
                    .ae
                    .context
                    .document
                    .items
                    .iter()
                    .find_map(|item| match item {
                        ProjectItem::Composition(comp) if comp.name == wanted => Some(comp.id),
                        _ => None,
                    });
                match found {
                    Some(id) => Value::Host(Host::Comp(id)),
                    None => return fail(format!("no composition called '{wanted}'")),
                }
            }
            "effect" | "sourceRectAtTime" => {
                let (comp, layer) = self.this_layer()?;
                return self.host_method(Host::Layer(comp, layer), name, args.to_vec());
            }
            _ if CONVERSIONS.contains(&name) => {
                let (comp, layer) = self.this_layer()?;
                return self.convert(comp, layer, name, args);
            }
            "rgbToHsl" => {
                let c = self.vector(&first)?;
                let at = |i: usize| c.get(i).copied().unwrap_or(0.0);
                let (r, g, b) = (at(0), at(1), at(2));
                let (max, min) = (r.max(g).max(b), r.min(g).min(b));
                let l = (max + min) / 2.0;
                let d = max - min;
                let (h, s) = if d == 0.0 {
                    (0.0, 0.0)
                } else {
                    let s = if l > 0.5 {
                        d / (2.0 - max - min)
                    } else {
                        d / (max + min)
                    };
                    let h = if max == r {
                        (g - b) / d + if g < b { 6.0 } else { 0.0 }
                    } else if max == g {
                        (b - r) / d + 2.0
                    } else {
                        (r - g) / d + 4.0
                    };
                    (h / 6.0, s)
                };
                self.numbers(&[h, s, l, c.get(3).copied().unwrap_or(1.0)])?
            }
            "hslToRgb" => {
                let c = self.vector(&first)?;
                let at = |i: usize| c.get(i).copied().unwrap_or(0.0);
                let (h, s, l) = (at(0), at(1), at(2));
                let q = if l < 0.5 {
                    l * (1.0 + s)
                } else {
                    l + s - l * s
                };
                let p = 2.0 * l - q;
                self.numbers(&[
                    hue_to_rgb(p, q, h + 1.0 / 3.0),
                    hue_to_rgb(p, q, h),
                    hue_to_rgb(p, q, h - 1.0 / 3.0),
                    c.get(3).copied().unwrap_or(1.0),
                ])?
            }
            "parseInt" => {
                let radix = self.number(&second)?;
                Value::Num(parse_int(self.text(&first).trim_start(), radix))
            }
            "parseFloat" => {
                let text = self.text(&first);
                let text = text.trim_start();
                // As much of the front of the text as reads as a number.
                let mut end = 0;
                for (i, c) in text.char_indices() {
                    let sign = i == 0 && (c == '-' || c == '+');
                    let point = c == '.' && !text.get(..i).is_some_and(|s| s.contains('.'));
                    if c.is_ascii_digit() || sign || point {
                        end = i + c.len_utf8();
                    } else {
                        break;
                    }
                }
                let after = text.get(end..).unwrap_or_default();
                if let Some(power) = after.strip_prefix(['e', 'E']).filter(|_| end > 0) {
                    let digits = power.strip_prefix(['+', '-']).unwrap_or(power);
                    let count = digits.chars().take_while(char::is_ascii_digit).count();
                    if count > 0 {
                        end += 1 + power.len() - digits.len() + count;
                    }
                }
                Value::Num(
                    text.get(..end)
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(f64::NAN),
                )
            }
            "isNaN" => Value::Bool(to_number(&first).is_nan()),
            "isFinite" => Value::Bool(to_number(&first).is_finite()),
            "Number" => Value::Num(to_number(&first)),
            "String" => Value::Str(Rc::from(self.text(&first).as_str())),
            "Boolean" => Value::Bool(self.truthy(first)?),
            _ => return fail(format!("'{name}' is not defined")),
        })
    }
}
