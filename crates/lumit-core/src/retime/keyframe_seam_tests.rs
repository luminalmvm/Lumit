use super::*;
use crate::time::Rational;

#[test]
fn a_map_shaped_curve_round_trips_exactly() -> Result<(), Box<dyn std::error::Error>> {
    let seed = Retime::single_ramp(
        Rational::new(2, 1)?,
        Rational::ZERO,
        Rational::ONE,
        Rational::new(3, 1)?,
        Ease::Linear,
    );
    let mapped = Retime::from_source_keyframes(&seed.source_keyframes()).ok_or("a curve")?;
    let again = Retime::from_source_keyframes(&mapped.source_keyframes()).ok_or("a curve")?;

    for i in 0..=20 {
        let t = f64::from(i) / 10.0;
        assert!(
            (mapped.evaluate(t) - again.evaluate(t)).abs() < 1e-9,
            "drifted at t={t}"
        );
    }
    Ok(())
}
