use super::closed::draw;
use super::*;

/// The dice `@rand01` rolls, kept off the numbers every effect uses for its
/// own.
const RAND01_ATTR: u32 = 96;

impl PointsStream {
    pub(crate) fn still(
        points: impl Iterator<Item = ([f32; 2], f32, f32)>,
        [r, g, b, a]: [f32; 4],
        projection: Projection,
    ) -> Self {
        let mut out = Self {
            projection,
            ..Self::default()
        };
        let colour = [r * a, g * a, b * a, a];
        for (i, ([x, y], size, rotation)) in points.take(CAP_HARD as usize).enumerate() {
            out.position.push([x, y, 0.0]);
            out.speed.push([0.0; 3]);
            out.age.push(0.0);
            out.life.push(1.0);
            out.size.push(size);
            out.rotation.push(rotation);
            out.colour.push(colour);
            out.id.push(i as u64);
        }
        out
    }

    /// The named column `name`, filled in for every point so it can be
    /// written, holding `width` numbers a point: 1, 2 or 4. A new one starts
    /// at 0, and one that was wider keeps nothing in the numbers it gives
    /// up. `None` for an empty name, for one starting with `@`, which is
    /// only ever read, and for a new name on a stream that carries
    /// [`NAMED_MAX`] already.
    pub fn named_mut(&mut self, name: &str, width: u8) -> Option<&mut Vec<[f32; 4]>> {
        if name.is_empty() || name.starts_with('@') {
            return None;
        }
        let n = self.len();
        let width = match width {
            0 | 1 => 1,
            2 => 2,
            _ => 4,
        };
        let at = match self.named.iter().position(|c| c.name == name) {
            Some(at) => at,
            None if self.named.len() < NAMED_MAX => {
                self.named.push(Named {
                    name: name.to_owned(),
                    ..Named::default()
                });
                self.named.len() - 1
            }
            None => return None,
        };
        let column = self.named.get_mut(at)?;
        column.values.resize(n, [0.0; 4]);
        if width < column.width {
            for value in &mut column.values {
                value
                    .iter_mut()
                    .skip(usize::from(width))
                    .for_each(|v| *v = 0.0);
            }
        }
        column.width = width;
        Some(&mut column.values)
    }

    /// What `name` reads, found once for a walk over the points.
    ///
    /// An empty name is the number each point carries. A name starting with
    /// `@` is worked out from the point and never stored, in any mix of
    /// capitals: `@index` its place in the stream, `@id`, `@x`, `@y` and
    /// `@z` where it is, `@n` how many points there are, `@indexnorm` its
    /// place from 0 at the first to 1 at the last, `@rand01` a roll of its
    /// own dice that is the same every frame, `@size`, `@age` and `@picked`.
    /// Anything else is a named column.
    #[must_use]
    pub fn column(&self, name: &str) -> Column {
        if name.is_empty() {
            return Column::Number;
        }
        let Some(built_in) = name.strip_prefix('@') else {
            let carried = |c: &Named| c.name == name && c.width > 0;
            let at = self.named.iter().position(carried);
            return at.map_or(Column::Nothing, Column::Named);
        };
        [
            ("index", Column::Index),
            ("id", Column::Id),
            ("x", Column::X),
            ("y", Column::Y),
            ("z", Column::Z),
            ("n", Column::Count),
            ("indexnorm", Column::IndexNorm),
            ("rand01", Column::Rand01),
            ("size", Column::Size),
            ("age", Column::Age),
            ("picked", Column::Picked),
        ]
        .into_iter()
        .find(|(want, _)| built_in.eq_ignore_ascii_case(want))
        .map_or(Column::Nothing, |(_, column)| column)
    }

    /// The group a name means: the picked points for an empty name, and
    /// [`column`](Self::column) for any other.
    #[must_use]
    pub fn group(&self, name: &str) -> Column {
        if name.is_empty() {
            Column::Picked
        } else {
            self.column(name)
        }
    }

    #[must_use]
    pub fn units(&self) -> f32 {
        if self.px_scale > 0.0 {
            self.px_scale
        } else {
            1.0
        }
    }

    /// What `column` reads at point `i` as one number, or `None` for a name
    /// nothing wrote. The one reader every effect goes through. An offset
    /// reads as its length, and a colour as how bright its first three
    /// numbers are.
    #[must_use]
    pub fn read(&self, column: Column, i: usize) -> Option<f32> {
        let place = |axis: usize| self.position.get(i).map_or(0.0, |p| p[axis]) / self.units();
        let of = |column: &[f32]| column.get(i).copied().unwrap_or(0.0);
        let id = self.id.get(i).copied().unwrap_or(0);
        Some(match column {
            Column::Number => self.index_of(i),
            Column::Named(at) => {
                let ([a, b, c, _], width) = self.whole(Column::Named(at), i)?;
                let luma = crate::fx::cpu::LUMA;
                match width {
                    2 => a.hypot(b),
                    4 => a * luma[0] + b * luma[1] + c * luma[2],
                    _ => a,
                }
            }
            Column::Index => i as f32,
            Column::Id => id as f32,
            Column::X => place(0),
            Column::Y => place(1),
            Column::Z => place(2),
            Column::Count => self.len() as f32,
            // A single point reads as the first.
            Column::IndexNorm => i as f32 / self.len().saturating_sub(1).max(1) as f32,
            Column::Rand01 => draw(0, id, RAND01_ATTR),
            Column::Size => of(&self.size) / self.units(),
            Column::Age => of(&self.age),
            Column::Picked => f32::from(u8::from(self.picked(i))),
            Column::Nothing => return None,
        })
    }

    /// Every number `column` holds at point `i`, and how many of the four
    /// are its value. Anything but a named column is one number.
    #[must_use]
    pub fn whole(&self, column: Column, i: usize) -> Option<([f32; 4], u8)> {
        let Column::Named(at) = column else {
            return Some(([self.read(column, i)?, 0.0, 0.0, 0.0], 1));
        };
        let named = self.named.get(at)?;
        let value = named.values.get(i).copied().unwrap_or([0.0; 4]);
        Some((value, named.width))
    }

    #[must_use]
    pub fn value(&self, name: &str, i: usize) -> Option<f32> {
        self.read(self.column(name), i)
    }

    /// [`value`](Self::value), with 0 for a name that reads nothing. So a
    /// name nobody wrote puts no point in a group.
    #[must_use]
    pub fn value_of(&self, name: &str, i: usize) -> f32 {
        self.value(name, i).unwrap_or(0.0)
    }

    /// Whether point `i` is in `group`: picked or not for the picked points,
    /// and for any other column a value above `threshold`.
    #[must_use]
    pub fn in_group(&self, group: Column, threshold: f32, i: usize) -> bool {
        match group {
            Column::Picked => self.picked(i),
            _ => self.read(group, i).unwrap_or(0.0) > threshold,
        }
    }

    /// Whether an effect acts on point `i`, by its Apply to, Group and
    /// Threshold rows: every point, the ones in the group, or the ones
    /// not in it. `group` is what [`group`](Self::group) made of the row.
    #[must_use]
    pub fn applies(&self, apply_to: u32, group: Column, threshold: f32, i: usize) -> bool {
        match apply_to {
            1 => self.in_group(group, threshold, i),
            2 => !self.in_group(group, threshold, i),
            _ => true,
        }
    }

    fn fill_named(&mut self) {
        let n = self.len();
        for column in &mut self.named {
            column.values.resize(n, [0.0; 4]);
        }
    }

    /// Point `i`'s stretch, `[1, 1]` where none was set.
    #[must_use]
    pub fn stretch_of(&self, i: usize) -> [f32; 2] {
        self.stretch.get(i).copied().unwrap_or([1.0; 2])
    }

    /// Whether point `i` is picked. Every point is until something says not.
    #[must_use]
    pub fn picked(&self, i: usize) -> bool {
        self.pick.get(i).is_none_or(|p| *p > 0.5)
    }

    /// The number point `i` carries, its place in the stream where none was
    /// set.
    #[must_use]
    pub fn index_of(&self, i: usize) -> f32 {
        self.index.get(i).copied().unwrap_or(i as f32)
    }

    pub fn stretch_mut(&mut self) -> &mut Vec<[f32; 2]> {
        let n = self.len();
        self.stretch.resize(n, [1.0; 2]);
        &mut self.stretch
    }

    pub fn pick_mut(&mut self) -> &mut Vec<f32> {
        let n = self.len();
        self.pick.resize(n, 1.0);
        &mut self.pick
    }

    pub fn index_mut(&mut self) -> &mut Vec<f32> {
        let n = self.len();
        for i in self.index.len()..n {
            self.index.push(i as f32);
        }
        self.index.truncate(n);
        &mut self.index
    }

    /// `other`'s points added after this stream's own. The camera stays this
    /// stream's. The result is no longer in `id` order.
    pub fn append(&mut self, other: &PointsStream) {
        // Fill the optional columns in first if either side carries one.
        // Decided here and not from the column in the loop, since a stream
        // with no points yet has every column empty.
        let stretch = !self.stretch.is_empty() || !other.stretch.is_empty();
        let pick = !self.pick.is_empty() || !other.pick.is_empty();
        let index = !self.index.is_empty() || !other.index.is_empty();
        if stretch {
            self.stretch_mut();
        }
        if pick {
            self.pick_mut();
        }
        if index {
            self.index_mut();
        }
        for i in 0..other.len() {
            if stretch {
                self.stretch.push(other.stretch_of(i));
            }
            if pick {
                self.pick.push(if other.picked(i) { 1.0 } else { 0.0 });
            }
            if index {
                self.index.push(other.index_of(i));
            }
        }
        // A named column either side carries goes across, and the side
        // without it reads 0. A name the two hold at different widths reads
        // nothing from here on, since one value cannot be made of both.
        self.fill_named();
        let n = self.len();
        for theirs in &other.named {
            if let Some(ours) = self.named.iter_mut().find(|c| c.name == theirs.name) {
                if ours.width != theirs.width {
                    ours.width = 0;
                }
            } else if self.named.len() < NAMED_MAX {
                self.named.push(Named {
                    name: theirs.name.clone(),
                    width: theirs.width,
                    values: vec![[0.0; 4]; n],
                });
            }
        }
        for ours in &mut self.named {
            let theirs = other.named.iter().find(|c| c.name == ours.name);
            let value = |i: usize| theirs.and_then(|c| c.values.get(i)).copied();
            ours.values
                .extend((0..other.len()).map(|i| value(i).unwrap_or([0.0; 4])));
            if ours.width == 0 {
                ours.values.fill([0.0; 4]);
            }
        }
        self.position.extend_from_slice(&other.position);
        self.speed.extend_from_slice(&other.speed);
        self.age.extend_from_slice(&other.age);
        self.life.extend_from_slice(&other.life);
        self.size.extend_from_slice(&other.size);
        self.rotation.extend_from_slice(&other.rotation);
        self.colour.extend_from_slice(&other.colour);
        self.id.extend_from_slice(&other.id);
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.id.len()
    }

    /// **What a 2D consumer reads**: particle `i` where the camera puts
    /// it on the layer's own plane.
    ///
    /// The wire carries one type. A consumer that declares 3D awareness on its
    /// port ([`crate::fx::schema::Port::three_d`]) reads [`position`](Self::position)
    /// and does its own geometry; everything else — the Points sample driver,
    /// and the whole 2D half of the family — reads this, and on a 2D layer the
    /// two are the same numbers.
    #[must_use]
    pub fn projected(&self, i: usize) -> [f32; 2] {
        self.position
            .get(i)
            .map_or([0.0; 2], |p| self.projection.apply(*p).0)
    }

    /// How much particle `i` foreshortens: 1 on the plane, less further off,
    /// more nearer, and **nought** for a particle at or behind the camera.
    #[must_use]
    pub fn depth_scale(&self, i: usize) -> f32 {
        self.position
            .get(i)
            .map_or(0.0, |p| self.projection.apply(*p).1)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.id.is_empty()
    }

    /// The same stream in a raster `px_scale` times the size it was evaluated
    /// at.
    ///
    /// A stream read off a *wire* is evaluated once, in px@comp, because that is
    /// the unit a consumer reads it as data in.
    #[must_use]
    pub fn rescaled(&self, px_scale: f32) -> PointsStream {
        let s = px_scale.max(1e-6);
        if s == 1.0 {
            return self.clone();
        }
        let scale3 = |v: &Vec<[f32; 3]>| -> Vec<[f32; 3]> {
            v.iter().map(|p| [p[0] * s, p[1] * s, p[2] * s]).collect()
        };
        PointsStream {
            position: scale3(&self.position),
            speed: scale3(&self.speed),
            age: self.age.clone(),
            life: self.life.clone(),
            size: self.size.iter().map(|d| d * s).collect(),
            rotation: self.rotation.clone(),
            colour: self.colour.clone(),
            id: self.id.clone(),
            projection: self.projection.rescaled(s),
            stretch: self.stretch.clone(),
            pick: self.pick.clone(),
            index: self.index.clone(),
            named: self.named.clone(),
            px_scale: s * self.units(),
        }
    }

    /// Where particle `id` was in `past`, or `None` if it was not alive then.
    ///
    /// **A merge, not a search**: both streams are ordered by birth
    /// index ascending — a fact of the evaluation rather than a scheduling
    /// artefact (particulate.md §5) — so a walk that only ever moves forwards
    /// answers every particle of one stream against another in one pass, and an
    /// `id` behind the walk is looked up afresh. `cursor` is that walk's place
    /// in `past`, carried by the caller from one particle to the next.
    #[must_use]
    pub fn seek_id(past: &PointsStream, id: u64, cursor: &mut usize) -> Option<usize> {
        if past.id.get(*cursor).is_none_or(|got| *got > id) {
            *cursor = past.id.partition_point(|got| *got < id);
        }
        while past.id.get(*cursor).is_some_and(|got| *got < id) {
            *cursor += 1;
        }
        (past.id.get(*cursor) == Some(&id)).then_some(*cursor)
    }

    /// The points furthest from the camera first, so a draw in that order
    /// lays the near ones on top. Points the same distance off keep the order
    /// they were in, and on a 2D layer nothing moves.
    pub fn sort_far_to_near(&mut self) {
        if self.projection.is_flat() {
            return;
        }
        let near: Vec<f32> = (0..self.len()).map(|i| self.depth_scale(i)).collect();
        let mut order: Vec<usize> = (0..self.len()).collect();
        order.sort_by(|a, b| near[*a].total_cmp(&near[*b]));
        self.reorder(&order);
    }

    /// The points in ascending `id` order, which is the order Trail and the
    /// other readers walk a stream in. Points with the same `id` keep the
    /// order they were in.
    pub fn sort_by_id(&mut self) {
        if self.id.is_sorted() {
            return;
        }
        let mut order: Vec<usize> = (0..self.len()).collect();
        order.sort_by_key(|i| self.id.get(*i).copied().unwrap_or(0));
        self.reorder(&order);
    }

    /// The same points in another order: place `k` takes the point that was
    /// at `order[k]`.
    pub(crate) fn reorder(&mut self, order: &[usize]) {
        fn pick<T: Copy>(v: &mut Vec<T>, order: &[usize]) {
            *v = order.iter().filter_map(|i| v.get(*i).copied()).collect();
        }
        self.fill_named();
        pick(&mut self.position, order);
        pick(&mut self.speed, order);
        pick(&mut self.age, order);
        pick(&mut self.life, order);
        pick(&mut self.size, order);
        pick(&mut self.rotation, order);
        pick(&mut self.colour, order);
        pick(&mut self.id, order);
        pick(&mut self.stretch, order);
        pick(&mut self.pick, order);
        pick(&mut self.index, order);
        for column in &mut self.named {
            pick(&mut column.values, order);
        }
    }

    pub(crate) fn reserve(&mut self, more: usize) {
        self.position.reserve(more);
        self.speed.reserve(more);
        self.age.reserve(more);
        self.life.reserve(more);
        self.size.reserve(more);
        self.rotation.reserve(more);
        self.colour.reserve(more);
        self.id.reserve(more);
    }

    pub fn retain(&mut self, keep: impl FnMut(usize) -> bool) {
        let flags: Vec<bool> = (0..self.len()).map(keep).collect();
        fn sift<T>(v: &mut Vec<T>, flags: &[bool]) {
            let mut i = 0;
            v.retain(|_| {
                i += 1;
                flags.get(i - 1).copied().unwrap_or(false)
            });
        }
        sift(&mut self.position, &flags);
        sift(&mut self.speed, &flags);
        sift(&mut self.age, &flags);
        sift(&mut self.life, &flags);
        sift(&mut self.size, &flags);
        sift(&mut self.rotation, &flags);
        sift(&mut self.colour, &flags);
        sift(&mut self.id, &flags);
        if !self.stretch.is_empty() {
            sift(&mut self.stretch, &flags);
        }
        if !self.pick.is_empty() {
            sift(&mut self.pick, &flags);
        }
        if !self.index.is_empty() {
            sift(&mut self.index, &flags);
        }
        for column in &mut self.named {
            sift(&mut column.values, &flags);
        }
    }

    /// Keep the **newest `n`** particles by birth index, dropping the rest.
    ///
    /// The degradation rung: under governor pressure the effect draws
    /// the newest half, halving again as pressure demands. It is the cap rule
    /// applied a second time, so what vanishes under pressure is what would
    /// have vanished under a smaller cap — deterministic, and identical from
    /// any scrub direction. Interaction only; never on export (docs/06 §6.2).
    pub fn keep_newest(&mut self, n: usize) {
        let len = self.len();
        if n >= len {
            return;
        }
        let cut = len - n;
        self.fill_named();
        for column in &mut self.named {
            column.values.drain(..cut);
        }
        self.position.drain(..cut);
        self.speed.drain(..cut);
        self.age.drain(..cut);
        self.life.drain(..cut);
        self.size.drain(..cut);
        self.rotation.drain(..cut);
        self.colour.drain(..cut);
        self.id.drain(..cut);
        for column in [&mut self.pick, &mut self.index] {
            if column.len() == len {
                column.drain(..cut);
            }
        }
        if self.stretch.len() == len {
            self.stretch.drain(..cut);
        }
    }

    pub fn join(&mut self, other: &PointsStream, n: u64) {
        if n == 0 {
            *self = other.clone();
            return;
        }
        let mut more = other.clone();
        more.id.iter_mut().for_each(|id| *id |= n << 32);
        self.append(&more);
        self.keep_newest(CAP_HARD as usize);
    }
}
