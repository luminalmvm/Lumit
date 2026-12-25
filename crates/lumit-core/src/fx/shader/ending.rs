use super::SHADE_CALL;

const COVERAGE: &str = "0.0), vec4<f32>(3.4e38, 3.4e38, 3.4e38, 1.0));";
const DATA: &str = "-3.4e38), vec4<f32>(3.4e38, 3.4e38, 3.4e38, 3.4e38));";

pub(super) fn of(epilogue: &str, name: &str, passes: &[&str]) -> String {
    let ending = epilogue.replace(SHADE_CALL, &format!("var c = {name}(uv);"));
    if passes.last() == Some(&name) {
        ending
    } else {
        ending.replace(COVERAGE, DATA)
    }
}
