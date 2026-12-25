//! Grid's behaviour.

use super::*;

impl EffectDef for GridDef {
    fn schema(&self) -> &'static EffectSchema {
        &<Grid as EffectMetadata>::SCHEMA
    }

    fn signature(&self) -> Signature {
        Signature::Image {
            inputs: &[],
            extra: POINTS_OUT,
        }
    }

    fn resolve_derived(&self, cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
        push(Grid::DERIVED_PX_SCALE, Value::Float(cx.px_scale));
    }

    /// Lines hides the Points rows rather than greying them, since a group
    /// can only answer to one dropdown and the Rings rows already answer to
    /// Layout.
    fn row_state(&self, inst: &EffectInstance) -> RowState {
        let lines = matches!(inst.param("kind"), Some(EffectValue::Choice(1)));
        RowState {
            hidden: if lines {
                POINTS_ONLY.to_vec()
            } else {
                Vec::new()
            },
            ..RowState::default()
        }
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        let grid = Grid::read(p);
        if grid.kind == 1 {
            GridLines::of(&grid, Grid::px_scale_of(p)).draw(rgba, w, h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ball_with_no_points_is_not_walked_plane_by_plane() {
        let ball = |open_top| Grid {
            layout: 6,
            open_top,
            rim_wave: 0.0,
            columns: 100,
            rows: 100,
            planes: 100_000,
            max_points: 50,
            ..Grid::read(Params::EMPTY)
        };
        let flat = points::Projection::default();
        assert_eq!(GridLayout::from_code(6), GridLayout::Sphere);
        assert_eq!(ball(0.0).stream(flat).len(), 50);
        let start = std::time::Instant::now();
        assert!(ball(180.0).stream(flat).is_empty());
        assert!(start.elapsed().as_secs() < 2);
    }
}
