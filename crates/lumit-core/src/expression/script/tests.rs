#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;

fn answer(source: &str) -> Result<Answer, String> {
    let program = compile(source)?;
    run(
        &program,
        &ExpressionContext::detached(),
        Slot::default(),
        &[],
    )
}

fn num(source: &str) -> f64 {
    match answer(source) {
        Ok(Answer::Number(n)) => n,
        other => panic!("{source}: {other:?}"),
    }
}

fn list(source: &str) -> Vec<f64> {
    match answer(source) {
        Ok(Answer::List(list)) => list,
        other => panic!("{source}: {other:?}"),
    }
}

fn text(source: &str) -> String {
    match answer(source) {
        Ok(Answer::Text(text)) => text,
        other => panic!("{source}: {other:?}"),
    }
}

#[test]
fn the_language_an_expression_is_written_in_runs() {
    assert_eq!(num("var a = 2\rvar b = 3\ra * b"), 6.0);
    assert_eq!(num("twice(4); function twice(x) { return x * 2 }"), 8.0);
    assert_eq!(
        num("var n = 0; for (var i = 0; i < 5; i++) { if (i == 3) continue; n += i } n"),
        7.0
    );
    assert_eq!(num("var n = 10; while (n > 3) n -= 2; n"), 2.0);
    assert_eq!(num("var n = 0; do { n++ } while (n < 4); n"), 4.0);
    assert_eq!(num("if (1 > 2) { 10 } else { 20 }"), 20.0);
    assert_eq!(num("x = 5; x > 3 ? x * 2 : 0"), 10.0);
    assert_eq!(num("const [a, , c] = [1, 2, 3]; a + c"), 4.0);
    assert_eq!(
        num("let total = 0; for (const n of [1, 2, 3]) total += n; total"),
        6.0
    );
    assert_eq!(
        num("var keys = ''; for (var k in {a: 1, b: 2}) keys += k; keys.length"),
        2.0
    );
    assert_eq!(
        num("var o = {a: 1, 'b': 2}; o.c = 3; o.a + o['b'] + o.c"),
        6.0
    );
    assert_eq!(
        num("[1, 2, 3, 4].filter(n => n % 2 == 0).map(function (n) { return n * 10 }).reduce((a, b) => a + b, 0)"),
        60.0
    );
    assert_eq!(
        num("var out = 0; try { missing() } catch (e) { out = 7 } finally { out += 1 } out"),
        8.0
    );
    assert_eq!(
        num("switch (2) { case 1: 10; break; case 2: 20; break; default: 30 }"),
        20.0
    );
    assert_eq!(
        num("function make() { var n = 0; return function () { n += 1; return n } } var f = make(); f(); f()"),
        2.0
    );
    assert_eq!(num("typeof nothing == 'undefined' ? 1 : 0"), 1.0);
    assert_eq!(
        num("var a = [3, 1, 2]; a.sort((x, y) => x - y); a[0] + a.indexOf(3)"),
        3.0
    );
    assert_eq!(num("var i = 1; var j = i++ + ++i; j * 2 ** 2"), 16.0);
    assert_eq!(
        num("(5 & 3) + (5 | 3) + (1 << 4) + (null ?? 2) + (0 || 4) + (1 && 8)"),
        38.0
    );
    assert_eq!(
        num("Math.max(1, Math.round(2.5), Math.floor(-0.5)) + Math.PI - Math.PI"),
        3.0
    );
    assert_eq!(
        num("parseInt('12px') + parseFloat('0.5em') + Number('2')"),
        14.5
    );
    assert_eq!(text("`${1 + 1} of ${'three'.toUpperCase()}`"), "2 of THREE");
    assert_eq!(
        text("'a,b'.split(',').reverse().join('-') + (7).toFixed(1) + 'x'.padStart(3, '.')"),
        "b-a7.0..x"
    );
    assert_eq!(
        text("'shake'.slice(1, 3) + 'shake'.indexOf('k') + 1.5"),
        "ha31.5"
    );
}

#[test]
fn the_rarer_parts_of_the_language_do_as_javascript_does() {
    for (source, want) in [
        (
            "var total = 10; function sum(a) { var total; total = 0; for (var n of a) total += n; \
             return total } sum([1, 2, 3]) + total",
            16.0,
        ),
        ("function f(a, b = a * 2) { return b } f(3) + f(1, 4)", 10.0),
        ("var f = (a, b = (1 + 1)) => a * b; f(5) + f(5, 1)", 15.0),
        ("Math.max(...[1, 5, 3])", 5.0),
        ("[0, ...[1, 2], ...'ab'].length", 5.0),
        ("var o = {a: 1, b: 2}; var p = {...o, a: 5}; p.a + p.b", 7.0),
        ("true?.5:1", 0.5),
        ("'a b c'.indexOf(' ', 2)", 3.0),
        ("'é b c'.indexOf(' ', 2)", 3.0),
        ("[1, 2, 1].indexOf(1, 1)", 2.0),
        ("[1, 2, 1].lastIndexOf(1)", 2.0),
        ("'a b c'.split(' ', 2).length", 2.0),
        (
            "'abc'.startsWith('b', 1) && 'abc'.endsWith('b', 2) ? 1 : 0",
            1.0,
        ),
        ("var i = 0, a = [1, 2]; a[i++] += 5; a[0] * 10 + i", 61.0),
        (
            "var f = function g(n) { return n < 2 ? 1 : n * g(n - 1) }; f(4)",
            24.0,
        ),
        ("for (var k in [7, 8]) {} k", 1.0),
        ("'\\u{1F600}'.length", 1.0),
    ] {
        assert_eq!(num(source), want, "{source}");
    }
    let words = |source: &str| {
        crate::expression::evaluate_text(Language::JavaScript, source, None).unwrap()
    };
    assert_eq!(words("['a', 'b']"), "a,b");
    assert_eq!(words("1 < 2"), "true");
}

#[test]
fn numbers_read_and_write_in_other_bases() {
    assert_eq!(
        num("parseInt('ff', 16) + parseInt('0x10') + parseInt('12px')"),
        283.0
    );
    assert_eq!(num("parseInt('-101', 2) + Number('0x1F')"), 26.0);
    assert!(num("parseInt('zz', 16)").is_nan());
    assert_eq!(
        text("(255).toString(16) + (-5).toString(2) + (0.5).toString(2)"),
        "ff-1010.1"
    );
    assert_eq!(
        text("(2.5).toFixed(0) + ' ' + (1.005).toFixed(2) + ' ' + (3).toFixed(1)"),
        "3 1.00 3.0"
    );
    assert_eq!(
        text("Math.ceil(-0.5) + ' ' + Math.round(-0.2).toFixed(1) + ' ' + 1e-7 + ' ' + 1e21"),
        "0 0.0 1e-7 1e+21"
    );
    assert_eq!(num("parseFloat('1.5e2px') + (4294967297 | 0)"), 151.0);
    assert!(num("Number('inf')").is_nan());
    assert_eq!(
        text("'shake'.substring(3, 1) + 'shake'.substring(0, 'shake'.indexOf('x'))"),
        "ha"
    );
}

#[test]
fn lists_add_and_scale_the_way_after_effects_has_them() {
    assert_eq!(list("[10, 20] + [1, 2]"), [11.0, 22.0]);
    assert_eq!(list("[10, 20] - [1, 2] * 2"), [8.0, 16.0]);
    assert_eq!(list("[10, 20] / 2 + 1"), [6.0, 10.0]);
    assert_eq!(list("-[1, 2]"), [-1.0, -2.0]);
    assert_eq!(list("add([1, 2, 3], [1, 1])"), [2.0, 3.0, 3.0]);
    assert_eq!(num("length([3, 4]) + length([0, 0], [3, 4])"), 10.0);
    assert_eq!(list("linear(5, 0, 10, [0, 0], [100, 50])"), [50.0, 25.0]);
    assert_eq!(
        num("ease(0.5, 10, 20) + easeIn(0, 5, 9) + easeOut(1, 5, 9)"),
        29.0
    );
    assert_eq!(list("clamp([12, -3], 0, 10)"), [10.0, 0.0]);
    assert_eq!(list("mul(normalize([0, 5]), 2)"), [0.0, 2.0]);
    assert_eq!(
        num("dot([1, 2], [3, 4]) + cross([1, 0, 0], [0, 1, 0])[2]"),
        12.0
    );
    assert_eq!(
        num("Math.round(radiansToDegrees(Math.PI) + degreesToRadians(0))"),
        180.0
    );
    let round_trip = list("hslToRgb(rgbToHsl([0.25, 0.5, 0.75, 1]))");
    for (got, want) in round_trip.iter().zip([0.25, 0.5, 0.75, 1.0]) {
        assert!((got - want).abs() < 1e-9, "{round_trip:?}");
    }
}

#[test]
fn a_runaway_expression_stops() {
    assert!(answer("while (true) {}").is_err());
    let broken = "/* a\r\nb */ var a = `one\ntwo ${1 +}`";
    assert!(answer(broken).is_err_and(|why| why.contains("line 3")));
    let later = "var a = `one\ntwo`; 'three\\\nfour'; 1 +";
    assert!(answer(later).is_err_and(|why| why.contains("line 3")));
    assert!(answer("try { while (true) {} } catch (e) { 1 }").is_err());
    assert!(answer("function f() { return f() } f()").is_err());
    assert!(answer("var a = []; while (true) a.push(1)").is_err());
    assert!(answer("var s = 'x'; while (true) s += s").is_err());
    assert!(compile(&"(".repeat(5000)).is_err());
    assert!(compile(&format!("{}1{}", "[".repeat(5000), "]".repeat(5000))).is_err());
    assert_eq!(num("var a = []; a.push(a); a.length"), 1.0);
    assert!(compile(&format!("1{}", "+1".repeat(60_000))).is_err());
    assert!(compile(&format!("time{}", ".b".repeat(60_000))).is_err());
    assert_eq!(num(&format!("1{}", "+1".repeat(50))), 51.0);
    assert_eq!(
        text("var a = [1]; a.push(a); a + ''"),
        "1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,"
    );
    assert!(num("var a = []; a[0] = a; +a").is_nan());
    assert!(answer("var a = 0; for (var i = 0; i < 50000; i++) a = [a]; a").is_ok());
    assert!(answer("var a = []; a[16383] = 0; while (true) a * 2").is_err());
    assert!(answer("var s = 'x'.repeat(1000000); while (true) s.charAt(0)").is_err());
    assert_eq!(
        num("function f() { return f() } var n = 0; for (var i = 0; i < 70; i++) { try { f() } catch (e) { n++ } } function g() { return 1 } n + g()"),
        71.0
    );

    for refused in ["new Date()", "1 +", "'open", "a = ", "{ 1", "/* open"] {
        assert!(compile(refused).is_err(), "{refused}");
    }
    assert!(answer("nonesuch + 1").is_err());
    assert!(answer("undefined.x").is_err());
    assert!(answer("var f = 3; f()").is_err());
}

#[test]
fn random_numbers_are_the_same_every_time() {
    let draw = "seedRandom(4, true); [random(), random(10), random(5, 6)]";
    let first = list(draw);
    assert_eq!(first, list(draw));
    assert!(first[0] >= 0.0 && first[0] < 1.0 && first[2] >= 5.0 && first[2] < 6.0);
    assert_ne!(first[0], first[1] / 10.0, "each draw is a new number");
    assert_ne!(
        first,
        list("seedRandom(5, true); [random(), random(10), random(5, 6)]")
    );
    let bell = num("seedRandom(1, true); gaussRandom()");
    assert!(bell > -2.0 && bell < 3.0);
    assert_eq!(num("noise([2, 3])"), 0.0);
}

#[test]
fn a_slot_is_kept_with_its_property() {
    let mut extra = serde_json::Map::new();
    let pair = Slot::new(&[960.0, 540.0], 1, 9);
    pair.write(&mut extra);
    assert_eq!(Slot::read(&extra), pair);
    assert_eq!(pair.own(), Some(540.0));

    let one = Slot::new(&[30.0], 0, 0);
    one.write(&mut extra);
    assert_eq!(Slot::read(&extra), one);

    Slot::default().write(&mut extra);
    assert!(extra.is_empty());
    assert_eq!(Slot::read(&extra).own(), None);
}

#[test]
fn text_and_optional_steps_read_as_javascript_does() {
    assert_eq!(
        text(r#"typeof [1, 2].bogus + typeof "a".bogus"#),
        "undefinedundefined"
    );
    assert_eq!(num("var o = {}; o.a?.b.c == undefined ? 1 : 0"), 1.0);
    assert_eq!(num("var o = {}; o.a?.b.c(o.x.y) == undefined ? 1 : 0"), 1.0);
    assert_eq!(
        num("var o = {a: {b: [4, 5]}}; o?.a.b?.[1] + (o.n?.[0] ?? 2)"),
        7.0
    );
    assert_eq!(
        num("var o = {f: x => x * 2}; o.f?.(4) + (o.g?.(4) ?? 1)"),
        9.0
    );
    assert_eq!(text(r#""\uD83D\uDE00""#), "\u{1F600}");
    assert_eq!(text(r#"`a${"}" + `b${1}`}c`"#), "a}b1c");
    assert_eq!(text("'a\\\r\nb'"), "ab");
}
