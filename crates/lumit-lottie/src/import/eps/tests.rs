#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::time::{Duration, Instant};

use lumit_core::model::{Composition, Layer, LayerKind, ProjectItem};
use lumit_core::shape::modifier::ShapeEntry;
use lumit_core::shape::ShapeItem;
use lumit_import::report::Reason;

use super::super::svg::SvgLayers;
use super::super::Imported;
use super::import_as;
use crate::LottieError;

fn eps(body: &str) -> Vec<u8> {
    format!("%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 200 100\n%%EndComments\n{body}\n%%EOF\n")
        .into_bytes()
}

fn bring(bytes: &[u8], layers: SvgLayers) -> Result<Imported, LottieError> {
    import_as(bytes, Path::new("art.eps"), layers, &mut |_| true)
}

fn read(body: &str) -> Imported {
    bring(&eps(body), SvgLayers::Parts).expect("an EPS")
}

fn comp(imported: &Imported) -> &Composition {
    match imported.items.first() {
        Some(ProjectItem::Composition(c)) => c,
        _ => panic!("the comp comes first"),
    }
}

fn gather<'a>(entries: &'a [ShapeEntry], out: &mut Vec<&'a ShapeItem>) {
    for entry in entries {
        match entry {
            ShapeEntry::Item(item) => out.push(item),
            ShapeEntry::Group(g) => gather(&g.entries, out),
            ShapeEntry::Modifier(_) => {}
        }
    }
}

fn items(layer: &Layer) -> Vec<&ShapeItem> {
    let mut out = Vec::new();
    match &layer.kind {
        LayerKind::Shape { contents } => gather(contents, &mut out),
        _ => panic!("a Shape layer"),
    }
    out
}

fn drawn(imported: &Imported) -> Vec<&ShapeItem> {
    comp(imported).layers.iter().flat_map(items).collect()
}

fn corners(item: &ShapeItem) -> [f64; 4] {
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for v in &item.path.vertices {
        b = [
            b[0].min(v.pos.0),
            b[1].min(v.pos.1),
            b[2].max(v.pos.0),
            b[3].max(v.pos.1),
        ];
    }
    b.map(|n| (n * 100.0).round() / 100.0)
}

fn told(imported: &Imported) -> Vec<String> {
    let mut out: Vec<String> = imported
        .report
        .iter()
        .map(|row| match &row.reason {
            Reason::ShapeOperatorNotCarried { name } => format!("-{name}"),
            Reason::ShapeOperatorApproximated { name } => format!("~{name}"),
            other => other.to_string(),
        })
        .collect();
    out.sort();
    out
}

fn sent(item: &ShapeItem) -> [u8; 3] {
    let [r, g, b, _] = item.fill.as_ref().expect("a fill");
    [r, g, b].map(|v| {
        let v = v.value_at(0.0);
        let v = if v <= 0.003_130_8 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (v * 255.0).round() as u8
    })
}

#[test]
fn fills_strokes_and_transforms_land_where_postscript_draws_them() {
    let imported = read(
        "/box { newpath 0 0 moveto 1 0 rlineto 0 1 rlineto -1 0 rlineto closepath } bind def
         gsave 20 10 translate 30 40 scale 1 0 0 setrgbcolor box
         gsave fill grestore 0 setgray 0.1 setlinewidth grestore
         100 50 translate 90 rotate 0 0 1 setrgbcolor box 10 10 scale box fill
         2 setlinewidth newpath 0 0 moveto 1 1 lineto stroke",
    );
    let c = comp(&imported);
    assert_eq!((c.width, c.height, c.layers.len()), (200, 100, 1));
    let art = drawn(&imported);
    assert_eq!(corners(art[0]), [20.0, 50.0, 50.0, 90.0]);
    assert_eq!(sent(art[0]), [255, 0, 0]);
    assert_eq!(corners(art[1]), [90.0, 40.0, 100.0, 50.0]);
    assert_eq!(sent(art[1]), [0, 0, 255]);
    assert!(art[2].fill.is_none());
    assert!((art[2].stroke_width.value_at(0.0) - 20.0).abs() < 1e-3);
    assert!(told(&imported).is_empty(), "{:?}", told(&imported));
}

#[test]
fn ink_colours_come_across_without_a_profile() {
    let imported = read(
        "1 0 0 0 setcmykcolor 0 0 10 10 rectfill
         0 0.5 1 0.5 setcmykcolor 20 0 10 10 rectfill
         [/Separation (Spot) /DeviceCMYK {dup 0 mul exch dup 0 exch 0 mul}] setcolorspace
         1 setcolor 40 0 10 10 rectfill",
    );
    let fills: Vec<[u8; 3]> = drawn(&imported).into_iter().map(sent).collect();
    assert_eq!(fills, [[0, 255, 255], [128, 64, 0], [255, 0, 255]]);
}

#[test]
fn a_clip_cuts_what_it_should_and_a_page_sized_one_is_dropped() {
    let imported = read(
        "0 0 200 100 rectclip
         gsave newpath 50 50 40 0 360 arc clip newpath 0 0 100 100 rectfill grestore
         150 0 20 20 rectfill",
    );
    let layer = &comp(&imported).layers[0];
    let art = items(layer);
    let whole = art
        .iter()
        .find(|i| corners(i) == [150.0, 80.0, 170.0, 100.0]);
    assert!(whole.is_some(), "the box past the clip");
    let cut = art.iter().any(|i| corners(i) == [10.0, 10.0, 90.0, 90.0]);
    assert!(cut, "the clip");
    assert_eq!(art.len(), 3, "the page-sized clip leaves nothing");
}

#[test]
fn a_smooth_shade_is_a_gradient() {
    let imported = read(
        "gsave 0 0 100 100 rectclip
         << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0] /Extend [true true]
            /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >>
         shfill grestore",
    );
    let art = drawn(&imported);
    assert_eq!(art.len(), 1);
    assert!(art[0].gradient > 0 && art[0].gradient_colour.is_some());
    assert!(told(&imported).is_empty(), "{:?}", told(&imported));
}

#[test]
fn illustrator_layers_become_layers_and_paths_come_apart() {
    let body = "%AI5_BeginLayer\n1 1 1 1 0 0 1 0 0 0 Lb\n(Back) Ln\n0 0 10 10 rectfill 20 0 10 10 rectfill\nLB\n%AI5_EndLayer--\n\
                %AI5_BeginLayer\n1 1 1 1 0 0 1 0 0 0 Lb\n(Front & top) Ln\n5 5 10 10 rectfill\nLB\n%AI5_EndLayer--\n";
    let body = format!("/Lb {{ 10 {{ pop }} repeat }} def /Ln {{ pop }} def /LB {{}} def\n{body}");
    let imported = read(&body);
    let names: Vec<&str> = comp(&imported)
        .layers
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(names, ["Front & top", "Back"]);
    let apart = bring(&eps(&body), SvgLayers::Paths).expect("an EPS");
    assert_eq!(comp(&apart).layers.len(), 3);
}

#[test]
fn what_cannot_be_drawn_is_named_and_the_rest_still_comes() {
    let imported = read(
        "/Helvetica findfont 12 scalefont setfont 10 10 moveto (Hello) show
         gsave 10 10 scale 2 2 8 [2 0 0 -2 0 2] currentfile /ASCIIHexDecode filter image
         00FF00FF>
         grestore
         3 4 wobble pop pop
         1 0 0 setrgbcolor
         42 /FontType resourcestatus { pop pop 0 0 10 10 rectfill } if",
    );
    assert_eq!(told(&imported), ["-Picture", "-Text", "-wobble"]);
    assert_eq!(drawn(&imported).len(), 1);
}

#[test]
fn raw_picture_bytes_end_where_the_drawing_goes_on() {
    let pictures = [
        "2 2 8 [2 0 0 2 0 0] currentfile image\nab)(",
        "2 2 8 [2 0 0 2 0 0] {currentfile 2 string readstring pop} image\r\nab)(",
        "(Binary) 4 StartData ab)(",
        "2 2 8 [2 0 0 2 0 0] <~>>>>>~> image",
    ];
    for picture in pictures {
        let imported = read(&format!("{picture}\n0 0 10 10 rectfill"));
        assert_eq!(drawn(&imported).len(), 1, "{picture}");
        let told = told(&imported);
        assert!(told.iter().all(|t| t == "-Picture"), "{picture}: {told:?}");
    }
}

#[test]
fn a_dos_header_is_read_past() {
    let inner = eps("0 0 10 10 rectfill");
    let mut bytes = vec![0xC5, 0xD0, 0xD3, 0xC6];
    for n in [30, inner.len() as u32, 0, 0, 30 + inner.len() as u32, 4] {
        bytes.extend(n.to_le_bytes());
    }
    bytes.extend([0xFF, 0xFF]);
    bytes.extend(&inner);
    bytes.extend(b"II*\0");
    let imported = bring(&bytes, SvgLayers::Parts).expect("an EPS");
    assert_eq!(drawn(&imported).len(), 1);
}

#[test]
fn a_broken_file_is_refused_or_reported() {
    for bytes in [
        &b""[..],
        b"hello",
        b"<svg/>",
        b"\xC5\xD0\xD3\xC6\xFF\xFF\xFF\xFF",
    ] {
        let made = bring(bytes, SvgLayers::Parts);
        assert!(matches!(made, Err(LottieError::NotEps)));
    }
    for body in [
        "pop",
        "10 10 lineto",
        "{ 1 2",
        "(open",
        "1 0 div",
        "/x load",
    ] {
        let made = bring(&eps(body), SvgLayers::Parts);
        assert!(matches!(made, Err(LottieError::BadEps(_))), "{body}");
    }
    let cut = read("0 0 10 10 rectfill 5 (never closed");
    assert_eq!(drawn(&cut).len(), 1);
    assert_eq!(told(&cut), ["-The drawing after a PostScript syntaxerror"]);
}

#[test]
fn a_hostile_file_is_stopped() {
    let many = "a".repeat(400);
    let long = "/s 10000000 string def /t 10000000 string def";
    let bodies = [
        String::from("{ } loop"),
        String::from("{ {exit} loop } loop"),
        String::from("/f { f } def f"),
        String::from("/f { { f } stopped pop f } def f"),
        String::from("{ 65535 array } loop"),
        String::from("{ 65535 string pop } loop"),
        String::from("0 0 moveto { 1 1 rlineto } loop"),
        String::from("0 0 moveto 20000 { 1 1 rlineto } repeat { gsave fill grestore } loop"),
        String::from("{ 0 0 1 1 rectclip newpath 0 0 2 1 0 360 arc clip } loop"),
        String::from("{ gsave } loop"),
        String::from("/s 60000 string def { s cvx exec } loop"),
        String::from(
            "/s 60000 string def /d 1 dict def \
             0 1 1000000000 { s exch 3 mod 255 put d s known pop s 0 s 0 get 1 add 255 mod put } for",
        ),
        String::from("/s 60000 string def /t 30001 string def t 30000 1 put { s t search pop pop } loop"),
        String::from("0 0 1 0 1e300 arc { 0 0 1 0 1e18 arc } loop"),
        "{".repeat(100_000),
        format!("{{ ({many}) currentfile exch pop pop }} loop"),
        "%%BeginFont\n".repeat(8_000),
        format!("{long} {{ s t cvs pop }} loop"),
        format!("{long} {{ s cvn pop }} loop"),
        format!("{long} {{ s t eq pop }} loop"),
        format!("{long} {{ s t lt pop }} loop"),
        format!("{long} {{ {{ s cvi }} stopped clear }} loop"),
        format!("{long} s 5 118 put s /ASCII85Decode filter /f exch def {{ {{ f read }} stopped clear }} loop"),
        format!("{{ {{ currentfile token }} stopped clear }} loop {}", "< ".repeat(1_000_000)),
        String::from("/m << /Matrix matrix /BBox 2000000 array /PaintProc { pop } >> def { { m execform } stopped clear } loop"),
        String::from("/a 2000000 array def a 0 /DeviceGray put { a setcolorspace } loop"),
    ];
    std::thread::scope(|scope| {
        for body in &bodies {
            scope.spawn(move || {
                let from = Instant::now();
                let made = bring(&eps(body), SvgLayers::Parts);
                let head: String = body.chars().take(60).collect();
                if let Err(e) = &made {
                    let typed = matches!(e, LottieError::BadEps(_) | LottieError::TooLarge(_));
                    assert!(typed, "{head}: {e}");
                }
                let took = from.elapsed();
                assert!(took < Duration::from_secs(30), "{head}: {took:?}");
            });
        }
    });
}

fn nested() -> Vec<String> {
    let shade = "/ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 1 1]";
    let wrap = "{ /p exch def << /FunctionType 3 /Domain [0 1] /Bounds [] /Encode [0 1] \
                /Functions [ /p load ] >> } repeat /g exch def";
    let mut out: Vec<String> = [
        "60000 { /exec load } repeat exec",
        "30000 { true /if load } repeat true /if load if",
        "60000 { /stopped load } repeat stopped",
        "/f { f } def f",
        "/f { f } bind def f",
        "/f { true { f } if } bind def f",
        "/f { true { f } { } ifelse } bind def f",
        "/f { { f } stopped { stop } if } bind def f",
        "/f { 1 { f } repeat } bind def f",
        "/f { { f } loop } bind def f",
        "/f { 1 1 1 { pop f } for } bind def f",
        "/f { [0] { pop f } forall } bind def f",
        "/f { (f) cvx exec } bind def f",
        "/f { 0 0 moveto { pop pop f } { } { } { } pathforall } bind def f",
        "/f { 1 1 8 [1 0 0 1 0 0] { f (a) } image } bind def f",
        "/f << /Matrix matrix /BBox [0 0 1 1] /PaintProc { pop f execform } bind >> def f execform",
        "/c [/Separation /A /DeviceGray { pop c setcolorspace 0 } bind] def c setcolorspace",
        "/c [/Separation /A /DeviceGray { setcolor 0 } bind] def c setcolorspace",
    ]
    .map(String::from)
    .to_vec();
    for own in [
        "{ me exec }",
        "{ true me if }",
        "{ me stopped }",
        "{ 1 me repeat }",
        "{ pop [ 0 ] me forall }",
        "{ clear 0 0 moveto me me me me pathforall }",
        "{ clear 1 1 8 [ 1 0 0 1 0 0 ] me image }",
    ] {
        out.push(format!(
            "/f {own} bind def 0 1 /f load length 1 sub {{ /i exch def \
             /f load i get /me eq {{ /f load i /f load put }} if }} for 0 f"
        ));
    }
    for deep in [0, 1, 7] {
        out.push(format!(
            "{{ pop s shfill 0 }} bind {deep} {wrap} /s << {shade} /Function /g load >> def s shfill"
        ));
        out.push(format!(
            "{{ pop p setpattern 0 }} bind {deep} {wrap} /p << /PatternType 2 /Shading \
             << {shade} /Function /g load >> >> matrix makepattern def p setpattern"
        ));
        out.push(format!(
            "{{ pop c setcolorspace 0 }} bind {deep} {wrap} \
             /c [/Separation /A /DeviceGray /g load] def c setcolorspace"
        ));
    }
    out
}

#[test]
fn deep_nesting_stops_before_the_stack_runs_out() {
    const CHILD: &str = "LUMIT_EPS_NESTED";
    const STACK: usize = 2 << 20;
    if let Ok(n) = std::env::var(CHILD) {
        let body = nested().remove(n.parse().unwrap());
        let run = move || {
            let made = bring(&eps(&body), SvgLayers::Parts);
            assert!(made.is_ok() || matches!(made, Err(LottieError::BadEps(_))));
        };
        let thread = std::thread::Builder::new().stack_size(STACK);
        thread.spawn(run).unwrap().join().unwrap();
        return;
    }
    let name = "import::eps::tests::deep_nesting_stops_before_the_stack_runs_out";
    let start = |n: usize| {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name])
            .env(CHILD, n.to_string())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap()
    };
    let mut fell = Vec::new();
    let bodies: Vec<_> = nested().into_iter().enumerate().collect();
    for few in bodies.chunks(4) {
        let children: Vec<_> = few.iter().map(|(n, body)| (body, start(*n))).collect();
        for (body, mut child) in children {
            let status = child.wait().unwrap();
            if !status.success() {
                fell.push(format!("{body}: {status}"));
            }
        }
    }
    assert!(fell.is_empty(), "{fell:#?}");
}

#[test]
fn going_through_a_list_inside_itself_keeps_no_copies_past_the_limit() {
    let deep = |make: &str, turn: &str| {
        let open = format!("a {{ {turn} ").repeat(60);
        let shut = "exit } forall ".repeat(60);
        bring(
            &eps(&format!("{make} {open} {shut} 0 0 9 9 rectfill")),
            SvgLayers::Parts,
        )
    };
    let table = "/a 60000 dict def 0 1 59999 { a exch 0 put } for";
    let made = deep(table, "pop pop");
    assert!(matches!(made, Err(LottieError::TooLarge(_))));
    assert!(deep("/a 65535 array def", "pop").is_ok());

    let live = read("/a [1 2 3] def a { a 2 9 put } forall /w exch def pop pop 0 0 w 5 rectfill");
    assert_eq!(corners(drawn(&live)[0]), [0.0, 95.0, 9.0, 100.0]);
}

#[test]
fn copies_made_over_and_over_count_towards_the_limit() {
    let bodies = [
        "0 0 moveto 30000 { 1 1 rlineto } repeat { gstate pop 0 0 moveto } loop",
        "/t 1000000 array def /d << /Width 1 /Height 1 /BitsPerComponent 8 \
         /MultipleDataSources true /DataSource t >> def t 0 { d image } put d image",
    ];
    let made = bodies.map(|body| bring(&eps(body), SvgLayers::Parts));
    let counted = |made: &_| matches!(made, Err(LottieError::TooLarge(e)) if e.contains("bytes"));
    assert!(made.iter().all(counted), "{made:?}");

    let inks = |count: usize| {
        let body = format!("[/DeviceN {count} array /DeviceGray {{ clear 0 }}] setcolorspace");
        bring(&eps(&format!("{body} 0 0 9 9 rectfill")), SvgLayers::Parts)
    };
    assert!(inks(32).is_ok());
    assert!(matches!(inks(300), Err(LottieError::BadEps(_))));
}

#[test]
fn a_cancel_stops_a_long_drawing() {
    let mut asked = 0;
    let made = import_as(
        &eps("0 0 10 10 rectfill { } loop"),
        Path::new("art.eps"),
        SvgLayers::Parts,
        &mut |_| {
            asked += 1;
            asked < 3
        },
    );
    assert!(matches!(made, Err(LottieError::Cancelled)));
    assert_eq!(asked, 3);
}
