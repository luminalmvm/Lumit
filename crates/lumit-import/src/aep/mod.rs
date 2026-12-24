//! Reading an After Effects project file directly
//! (docs/impl/ae-import.md §7, docs/11-AE-IMPORT.md §7).
//!
//! In plain terms: the other way into Lumit asks the user to run a script
//! inside After Effects, which writes a folder of JSON describing the project.
//! This way skips all of that and reads the `.aep` file itself. The catch is
//! that Adobe never documented the format, so what the parser knows it knows by
//! measurement: `tools/ae-bridge/fixtures/` holds one real `.aep` beside After
//! Effects' *own* written account of the same project, and
//! `tests/aep_differential.rs` compares them field by field. Nothing in here is
//! believed because it seemed likely; it is believed because the two agree.
//!
//! The important design decision is that this is a second *front end*, not a
//! second importer: [`parse_capture`] fills the very same [`Capture`] the
//! Bridge's bundle reader produces, so the mapping layer, the effect table, the
//! placeholders and the report are shared and untouched. When the file's item
//! tree cannot be read at all, [`parse_capture_or_footage`] — the entry
//! [`open_aep`] takes — falls back to the footage references alone rather than
//! refusing, and says which errors do and do not fall back. And the vocabulary is
//! funnelled: where the Bridge writes After Effects' own constant name
//! (`SCREEN`, `ALPHA_INVERTED`), this route translates the file's numeric code
//! into the same name through [`enums`], one table per enum, and a code no
//! table knows arrives as the number written out rather than as a guess.
//!
//! **Phase A** (this module) is the container and the structure: the project
//! block, the item tree, comp settings, and the layer stack with its timing,
//! parentage, switches and blend. **Phase B** ([`props`]) is the property
//! system — the `tdgp`/`tdbs`/`tdb4` trees, static values, keyframes, effects,
//! masks, markers and expressions. **Phase C** is the surface: [`crate::open_ae`]
//! routes a picked path to this reader or to the bundle reader by its magic, and
//! the File menu offers both. A text document (`btds`) is read for its words
//! and how they are set, and a gradient (`GCst`) for its colour and opacity
//! stops.
//!
//! One thing about the file is worth saying here because it shapes every
//! number this route reports: **an `.aep` stores only what is not at its
//! default**. A layer nobody moved has no Position record in it at all. So the
//! parser recovers a few hundred of the several thousand properties the
//! scripting DOM lists, and that is the right answer rather than a shortfall —
//! the rest are absent because After Effects would put them back at their
//! defaults too, which is exactly what the mapping layer does with an absent
//! property.
//!
//! Reimplemented in Rust from `forticheprod/aep_parser` (MIT, licence checked
//! 2026-08-21), its Python successor `forticheprod/py-aep` (MIT, licence checked
//! 2026-08-25 — the footage records here are read against its documented
//! layouts) and `boltframe/aftereffects-aep-parser` (Go, MIT), all read as
//! documentation. No code is vendored from any of them.

pub mod enums;
mod essential;
pub mod ffx;
pub(crate) mod props;
pub mod rifx;

use std::collections::HashMap;
use std::path::Path;

use crate::capture::{
    Capture, Comp, Item, Layer, Matte, MotionBlur, Project, Property, Switches, Unreadable,
};
use crate::{capture::Manifest, capture::Report, Bundle, BundleSource, ImportError, FORMAT};
use rifx::{
    bit, f32_at, i32_at, open_egg, rational_at, text_of, u16_at, u32_at, u8_at, Chunk, RifxError,
};

/// What can go wrong before there is anything worth mapping.
///
/// Everything smaller than this — an item whose descriptor is missing, a layer
/// record too short to read — is a *skip*, recorded as an [`Unreadable`] row so
/// the import report can name it, never a failure of the whole file
/// (docs/11 §7: "a parse failure on one chunk skips that chunk and continues").
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AepError {
    #[error(transparent)]
    Container(#[from] RifxError),
    #[error("this .aep project has no item tree")]
    NoItemTree,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub capture: Capture,
    /// The After Effects build that wrote the file, e.g. `26.0x67`, read from
    /// the `head` chunk's packed version word.
    pub ae_version: Option<String>,
    pub skipped: Vec<Unreadable>,
    /// The item tree could not be found, so the capture holds only the
    /// footage references carved out of the file — no project block, no
    /// comps, no layers (docs/11 §7's whole-file fallback, taken by
    /// [`parse_capture_or_footage`]). [`parse_capture`] never sets it.
    pub footage_only: bool,
}

/// Open an `.aep` and produce the same [`Bundle`] a Lumit Bridge folder does.
///
/// The manifest is synthesised: the format string and schema version are this
/// reader's own, the After Effects version comes out of the file, and there is
/// no Bridge version or export date because no Bridge was involved.
/// [`Bundle::source`] is what tells the report which route was taken, and
/// [`Bundle::footage_only`] whether the whole project came or only its
/// footage references did.
pub fn open_aep(path: &Path) -> Result<Bundle, ImportError> {
    let bytes = std::fs::read(path)?;
    let parsed = parse_capture_or_footage(&bytes)?;
    Ok(Bundle {
        manifest: Manifest {
            format: Some(FORMAT.to_string()),
            version: Some("1.0.0".to_string()),
            ae_version: parsed.ae_version,
            bridge_version: None,
            exported: None,
        },
        capture: parsed.capture,
        report: Report {
            unreadables: parsed.skipped,
        },
        source: BundleSource::Aep,
        footage_only: parsed.footage_only,
    })
}

/// Parse a whole project, or — when its structure is gone — its footage
/// references alone (docs/11 §7: "whole-file failure falls back to import
/// footage references only where the footage table is readable").
///
/// The front door for the direct route ([`open_aep`] takes this road), and
/// the one place the fallback is decided, so that it is a policy rather than
/// an accident. The rule for which failures fall back comes from what
/// [`parse_capture`] can fail with:
///
/// - [`AepError::Container`] means the bytes are not an After Effects project
///   at all — no `RIFX`, the wrong form type, or a header cut short. There is
///   nothing to carve footage out of, and doing so over arbitrary bytes would
///   find arbitrary chunks; the refusal stands as it is.
/// - [`AepError::NoItemTree`] means the container opened and walked but the
///   `LIST Fold` the whole project hangs off could not be reached: its own
///   name or size word is damaged, or a size word before it stopped the root
///   walk. The footage records underneath may be whole, so they are looked
///   for by their signature ([`rifx::carve`]) rather than through the tree.
///   Everything that needs the tree — folders, comps, layers, the project
///   block — is left out, not guessed at. When not one footage reference can
///   be recovered either, the refusal is the same `NoItemTree` as before, so
///   a file of rubbish never opens as an empty project.
///
/// Anything a *partial* walk skips inside a tree that did open is still a
/// skipped-chunk row from [`parse_capture`], not this fallback.
pub fn parse_capture_or_footage(bytes: &[u8]) -> Result<Parsed, AepError> {
    match parse_capture(bytes) {
        Err(AepError::NoItemTree) => {
            let items = read_footage_only(bytes);
            if items.is_empty() {
                return Err(AepError::NoItemTree);
            }
            let ae_version = open_egg(bytes)
                .ok()
                .and_then(|root| root.ok().find(|chunk| chunk.id == *b"head"))
                .and_then(|chunk| version_of(chunk.body));
            Ok(Parsed {
                capture: Capture {
                    project: None,
                    items,
                    comps: Vec::new(),
                },
                ae_version,
                skipped: Vec::new(),
                footage_only: true,
            })
        }
        other => other,
    }
}

/// The footage references alone, found by their signature wherever they sit
/// in the bytes — the walk [`parse_capture_or_footage`] takes when the item
/// tree cannot be.
///
/// A reference is an `Item` whose descriptor says footage and which either
/// names a file or is After Effects' own placeholder for one. A solid is
/// footage to After Effects and not a reference to anything, and a footage
/// record whose own path is damaged has nothing to relink, so neither is
/// kept. With no tree there is no folder to put an item in, so the parent is
/// left unknown rather than invented; an id met twice is one item.
fn read_footage_only(bytes: &[u8]) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    for entry in rifx::carve(bytes, *b"Item") {
        let inside: Vec<Chunk<'_>> = entry.children().ok().collect();
        let Some((kind_code, id, name)) = describe(&inside) else {
            continue;
        };
        if kind_code != enums::ITEM_FOOTAGE || items.iter().any(|item| item.id == Some(id)) {
            continue;
        }
        let item = read_footage(id, None, name, &inside);
        let is_reference = item.kind.as_deref() == Some("footage")
            && (item.path.is_some() || item.is_placeholder == Some(true));
        if is_reference {
            items.push(item);
        }
    }
    items
}

/// Parse a whole project out of the bytes of an `.aep`.
///
/// The caller does the reading, so this stays a pure function over a slice:
/// nothing here touches the filesystem, allocates from a length the file
/// declared, or can panic on a malformed byte.
///
/// Refuses a container with no item tree; [`parse_capture_or_footage`] is the
/// entry that falls back to the footage references in that case.
pub fn parse_capture(bytes: &[u8]) -> Result<Parsed, AepError> {
    let mut skipped = Vec::new();
    let mut root = Vec::new();
    for chunk in open_egg(bytes)? {
        match chunk {
            Ok(chunk) => root.push(chunk),
            Err(error) => {
                skipped.push(skip("the project", "RIFX", &error.to_string()));
                break;
            }
        }
    }

    let ae_version = root
        .iter()
        .find(|chunk| chunk.id == *b"head")
        .and_then(|chunk| version_of(chunk.body));

    let project = read_project(&root);
    let effects = props::read_definitions(&root);

    let Some(folder) = root.iter().find(|chunk| chunk.is_list(b"Fold")) else {
        return Err(AepError::NoItemTree);
    };

    let mut items = Vec::new();
    let mut comp_chunks = Vec::new();
    read_folder(folder.children().ok(), 0, &mut items, &mut comp_chunks);

    let by_id: HashMap<i64, usize> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| item.id.map(|id| (id, index)))
        .collect();

    // A precomp layer's "source size" is the size of the composition it points
    // at, and a comp's item row does not carry one — the size lives in the
    // comp's own `cdta`. So every comp's raster is read up front, before any
    // layer is, because a layer can name a comp that has not been walked yet.
    let by_comp_id: HashMap<i64, (f64, f64)> = comp_chunks
        .iter()
        .filter_map(|(id, chunk)| {
            let settings = chunk.children().ok().find(|c| c.id == *b"cdta")?;
            let width = u16_at(settings.body, 140)?;
            let height = u16_at(settings.body, 142)?;
            Some((*id, (f64::from(width), f64::from(height))))
        })
        .collect();

    let mut comps: Vec<Comp> = comp_chunks
        .into_iter()
        .map(|(id, c)| read_comp(id, &c, &items, &by_id, &by_comp_id, &effects, &mut skipped))
        .collect();
    essential::resolve(&mut comps, &items);

    Ok(Parsed {
        capture: Capture {
            project: Some(project),
            items,
            comps,
        },
        ae_version,
        skipped,
        footage_only: false,
    })
}

fn skip(where_: &str, what: &str, why: &str) -> Unreadable {
    Unreadable {
        comp: Some(where_.to_string()),
        layer: None,
        path: Some(what.to_string()),
        match_name: None,
        error: Some(why.to_string()),
    }
}

/// The After Effects build, out of `head`'s packed 32-bit version word.
///
/// The word is a bitfield rather than three numbers: the major version is split
/// across two runs (five bits at 26, three at 19, `major = a * 8 + b`), the
/// minor sits at 15, and the build number is the low byte. The fixture's
/// `0x0f100643` reads as 26.0x67, which is what After Effects wrote in the
/// bundle's manifest for the same sitting.
fn version_of(body: &[u8]) -> Option<String> {
    let word = u32_at(body, 4)?;
    let major = ((word >> 26) & 0x1F) * 8 + ((word >> 19) & 0x07);
    let minor = (word >> 15) & 0x0F;
    let build = word & 0xFF;
    Some(format!("{major}.{minor}x{build}"))
}

/// The project-wide settings, which live as loose chunks at the root rather
/// than inside any item.
///
/// Two of them are *presence* flags with no payload at all — `lnrb` for linear
/// blending, `lnrp` for linearising the working space — so the fact being read
/// is whether the chunk is there.
fn read_project(root: &[Chunk<'_>]) -> Project {
    let depth = root
        .iter()
        .find(|chunk| chunk.id == *b"nnhd")
        .or_else(|| root.iter().find(|chunk| chunk.id == *b"nhed"))
        .and_then(|chunk| u8_at(chunk.body, 24))
        .map(enums::bits_per_channel);

    let engine = root
        .iter()
        .find(|chunk| chunk.is_list(b"ExEn"))
        .and_then(|chunk| chunk.children().ok().find(|c| c.id == *b"Utf8"))
        .map(|chunk| chunk.text());

    // The working-space profile is the `Utf8` that follows the `PwCs` marker —
    // identified by the marker rather than by being the first profile envelope,
    // because the display space has an identical envelope right after it. An
    // unset slot holds a literal `{}`, which is the scripting DOM's "None".
    let working_space = root
        .windows(2)
        .find(|pair| {
            pair.first().is_some_and(|chunk| chunk.id == *b"PwCs")
                && pair.get(1).is_some_and(|chunk| chunk.id == *b"Utf8")
        })
        .and_then(|pair| pair.get(1))
        .map(|chunk| String::from_utf8_lossy(chunk.body).into_owned())
        .map(|profile| {
            if profile.trim() == "{}" {
                "None".to_string()
            } else {
                profile
            }
        });

    // The colour management settings are a `Utf8` of JSON at the root, told
    // apart by the key it always has. 1 is OCIO.
    let colour: Option<serde_json::Value> = root
        .iter()
        .filter(|chunk| chunk.id == *b"Utf8")
        .filter_map(|chunk| serde_json::from_str::<serde_json::Value>(&chunk.text()).ok())
        .find(|json| json.get("colorManagementSystem").is_some());
    let colour_system = colour
        .as_ref()
        .and_then(|json| json.get("colorManagementSystem")?.as_u64())
        .map(|system| if system == 1 { "OCIO" } else { "ADOBE" }.to_string());
    let ocio_config = colour
        .as_ref()
        .and_then(|json| json.get("ocioConfigurationFile")?.as_str())
        .filter(|config| !config.is_empty())
        .map(str::to_string);

    Project {
        bits_per_channel: depth,
        working_space,
        linear_blending: Some(root.iter().any(|chunk| chunk.id == *b"lnrb")),
        linearize_working_space: Some(root.iter().any(|chunk| chunk.id == *b"lnrp")),
        expression_engine: engine,
        colour_system,
        ocio_config,
    }
}

/// Walk one folder's items, depth first, which is the order the Bridge's walker
/// visits them in — so the two item lists line up entry for entry.
fn read_folder<'a>(
    children: impl Iterator<Item = Chunk<'a>>,
    parent_id: i64,
    items: &mut Vec<Item>,
    comps: &mut Vec<(i64, Chunk<'a>)>,
) {
    for entry in children {
        if !entry.is_list(b"Item") {
            continue;
        }
        let inside: Vec<Chunk<'_>> = entry.children().ok().collect();
        let Some((kind_code, id, name)) = describe(&inside) else {
            continue;
        };

        match kind_code {
            enums::ITEM_FOLDER => {
                items.push(Item {
                    id: Some(id),
                    name,
                    parent_id: Some(parent_id),
                    kind: Some("folder".to_string()),
                    ..Item::default()
                });
                if let Some(sub) = inside.iter().find(|chunk| chunk.is_list(b"Sfdr")) {
                    read_folder(sub.children().ok(), id, items, comps);
                }
            }
            enums::ITEM_COMP => {
                items.push(Item {
                    id: Some(id),
                    name,
                    parent_id: Some(parent_id),
                    kind: Some("comp".to_string()),
                    ..Item::default()
                });
                comps.push((id, entry));
            }
            enums::ITEM_FOOTAGE => {
                items.push(read_footage(id, Some(parent_id), name, &inside));
            }
            // An item type from a newer After Effects: keep the row so the
            // report can name it, and say what the file said.
            other => items.push(Item {
                id: Some(id),
                name,
                parent_id: Some(parent_id),
                kind: Some(other.to_string()),
                ..Item::default()
            }),
        }
    }
}

/// What an item's descriptor says about it: its kind code, its id, and the
/// name the user gave it — or `None` when the `idta` is missing or too short
/// to hold both, which makes the item unreadable rather than half-read.
///
/// An item After Effects displays under its file's name stores an *empty*
/// name chunk, so an empty one is no name rather than a name that happens to
/// be blank. Saying so here is what lets a footage item fall back to its file
/// name in [`read_footage`], and everything else to `(unnamed)`.
fn describe(inside: &[Chunk<'_>]) -> Option<(u16, i64, Option<String>)> {
    let descriptor = inside.iter().find(|chunk| chunk.id == *b"idta")?;
    let kind_code = u16_at(descriptor.body, 0)?;
    let id = u32_at(descriptor.body, 16).map(i64::from)?;
    let name = inside
        .iter()
        .find(|chunk| chunk.id == *b"Utf8")
        .map(|chunk| chunk.text())
        .filter(|name| !name.is_empty());
    Some((kind_code, id, name))
}

/// A footage item — which is also how After Effects stores a solid.
///
/// The size lives in the source-settings record `sspc`, shared by every kind of
/// footage. What tells a solid apart is the asset-info record `opti`, whose
/// first four bytes are `Soli`; a solid's colour and its *name* both live in
/// there, which is why a solid's own `Utf8` chunk is empty.
///
/// **The file's path is the item's identity**, and it is not in the item at
/// all: it lives in the alias record `LIST Als2` ▸ `alas`, whose body is JSON
/// with a `fullpath`. Without it a footage item imports with nothing to point
/// at, which is what made the whole Project panel arrive blank and relinking
/// find nothing — a relink matches siblings by their file names, and an item
/// with no path has no file name.
///
/// The **name** follows from it: an item the user never renamed has an empty
/// `Utf8` chunk, because After Effects displays such an item under its file's
/// own name. So an absent name falls back to the last component of the path,
/// which is the name After Effects itself was showing.
///
/// A **placeholder** — the row After Effects leaves when a source is deleted —
/// is an `opti` whose asset type is blank and whose type number is 2, and its
/// name sits in the same place a solid's does. `sspc`'s byte 115 is the
/// missing-at-save flag; a placeholder sets it too, so it is only read as
/// *missing* for an item that is not one, and the report says one thing rather
/// than two about the same row.
///
/// An **image sequence** says so in the same alias record: its
/// `target_is_folder` is set, because what the item points at is the folder the
/// numbered run lives in rather than any one file. Like the path beside it that
/// is a field naming itself rather than a byte offset, which is why it can be
/// read here.
///
/// The **interpretation** (Interpret Footage) is in `sspc` too, and is read
/// into the same fields a Lumit Bridge bundle fills, so both routes map it
/// one way. The offsets were checked against projects saved by After Effects
/// beside what its scripting reports for them. The colour settings are their
/// own records in `LIST CLRS`: `linl` holds Interpret As Linear Light, a
/// `prgb` is Preserve RGB, `ipws` set is Working Color Space, and the `Utf8`
/// after `ocsp` names the colour space the file is read in.
fn read_footage(
    id: i64,
    parent_id: Option<i64>,
    name: Option<String>,
    inside: &[Chunk<'_>],
) -> Item {
    let pin = inside.iter().find(|chunk| chunk.is_list(b"Pin "));
    let within: Vec<Chunk<'_>> = pin.map(|p| p.children().ok().collect()).unwrap_or_default();
    let settings = within.iter().find(|chunk| chunk.id == *b"sspc");
    let asset = within.iter().find(|chunk| chunk.id == *b"opti");
    let alias = alias_record(&within);
    let path = alias
        .as_ref()
        .and_then(|alias| alias.get("fullpath")?.as_str().map(str::to_string))
        .filter(|path| !path.is_empty());

    // **An image sequence says so in the alias**: `target_is_folder`,
    // because what the item points at is the folder the run lives in rather
    // than any one file. Like the path beside it, that is a field naming
    // itself and not a byte offset, which is why it can be read here while the
    // rest of the interpretation still waits for a fixture.
    //
    // A sequence also carries its name either side of the frame number, as two
    // extra `Utf8` chunks between the alias list and the asset record — a
    // single file has none. Nothing needs them yet (the run is re-read from
    // the folder), so they are recorded rather than acted on; they corroborate
    // the flag above, and they are the only thing After Effects knows about the
    // run that the folder itself does not say.
    let is_sequence = alias
        .as_ref()
        .and_then(|alias| alias.get("target_is_folder")?.as_bool())
        .unwrap_or(false);

    let run_names: Vec<String> = match (
        within.iter().position(|chunk| chunk.is_list(b"Als2")),
        within.iter().position(|chunk| chunk.id == *b"opti"),
    ) {
        (Some(after), Some(before)) => within
            .get(after + 1..before)
            .unwrap_or_default()
            .iter()
            .filter(|chunk| chunk.id == *b"Utf8")
            .map(Chunk::text)
            .filter(|part| !part.is_empty())
            .collect(),
        _ => Vec::new(),
    };

    let solid = asset.filter(|chunk| chunk.body.get(..4) == Some(b"Soli"));
    // A placeholder's asset type is four NUL bytes and its type number is 2.
    let placeholder = asset.filter(|chunk| {
        chunk.body.get(..4) == Some(&[0, 0, 0, 0]) && u16_at(chunk.body, 4) == Some(2)
    });
    let named_after = |chunk: &Chunk<'_>| {
        chunk
            .body
            .get(26..)
            .map(text_of)
            .filter(|stored| !stored.is_empty())
    };
    let (kind, name, colour) = match (solid, placeholder) {
        (Some(chunk), _) => (
            "solid",
            named_after(chunk).or(name),
            Some(vec![
                f64::from(f32_at(chunk.body, 14).unwrap_or_default()),
                f64::from(f32_at(chunk.body, 18).unwrap_or_default()),
                f64::from(f32_at(chunk.body, 22).unwrap_or_default()),
            ]),
        ),
        // The placeholder's own name sits at 10 rather than at 26 — its record
        // has no colour in front of it.
        (None, Some(chunk)) => (
            "footage",
            name.or_else(|| {
                chunk
                    .body
                    .get(10..)
                    .map(text_of)
                    .filter(|stored| !stored.is_empty())
            }),
            None,
        ),
        // The file's own name, taken apart by hand rather than by `Path`: the
        // path in the file is written in the separator of the machine that
        // wrote it, and a Windows path handed to `Path::file_name` on macOS
        // comes back whole.
        (None, None) => (
            "footage",
            name.or_else(|| path.as_deref().map(file_name).map(str::to_string)),
            None,
        ),
    };

    let missing = settings
        .and_then(|chunk| u8_at(chunk.body, 115))
        .is_some_and(|flag| flag != 0);

    // Rates are 16.16 fixed point. The file's own rate has a four-byte whole
    // part and the conform rate a two-byte one, and nought means no conform.
    let body = settings.map_or(&[][..], |chunk| chunk.body);
    let rate = |whole: Option<u32>, at: usize| {
        Some(f64::from(whole?) + f64::from(u16_at(body, at)?) / 65536.0)
    };
    let native_fps = rate(u32_at(body, 56), 60);
    let fps_override = rate(u16_at(body, 148).map(u32::from), 150);
    let fps = rate(u16_at(body, 152).map(u32::from), 154);
    let alpha = u8_at(body, 73).and_then(|mode| match mode {
        0 => Some("STRAIGHT"),
        1 => Some("PREMULTIPLIED"),
        2 => Some("IGNORE"),
        // 3 is a file with no alpha at all.
        _ => None,
    });
    let premul_colour = body
        .get(70..73)
        .map(|rgb| rgb.iter().map(|c| f64::from(*c) / 255.0).collect());
    let fields = match (u8_at(body, 83), u8_at(body, 87)) {
        (Some(0), _) | (None, _) => "OFF",
        (_, Some(1)) => "LOWER_FIELD_FIRST",
        _ => "UPPER_FIELD_FIRST",
    };
    const CADENCES: [&str; 10] = [
        "WSSWW",
        "SSWWW",
        "SWWWS",
        "WWWSS",
        "WWSSW",
        "WWWSW_24P_ADVANCE",
        "WWSWW_24P_ADVANCE",
        "WSWWW_24P_ADVANCE",
        "SWWWW_24P_ADVANCE",
        "WWWWS_24P_ADVANCE",
    ];
    let remove_pulldown = u8_at(body, 147)
        .and_then(|n| CADENCES.get(usize::from(n).checked_sub(1)?))
        .map(|cadence| cadence.to_string());
    let pixel_aspect = match (u32_at(body, 136), u32_at(body, 140)) {
        (Some(n), Some(d)) if n > 0 && d > 0 => Some(f64::from(n) / f64::from(d)),
        _ => None,
    };
    let clrs: Vec<Chunk<'_>> = within
        .iter()
        .find(|chunk| chunk.is_list(b"CLRS"))
        .map(|list| list.children().ok().collect())
        .unwrap_or_default();
    // 0 is off and 2 on for 32 bpc, which is what Lumit does unasked.
    let linear_light = clrs
        .iter()
        .find(|chunk| chunk.id == *b"linl")
        .and_then(|chunk| u8_at(chunk.body, 0))
        .map(|mode| mode == 1);
    // Media in the working space is taken as it is, the same as Preserve RGB.
    let preserve_rgb = clrs.iter().any(|chunk| chunk.id == *b"prgb")
        || clrs
            .iter()
            .find(|chunk| chunk.id == *b"ipws")
            .and_then(|chunk| u8_at(chunk.body, 0))
            == Some(1);
    let profile: Option<serde_json::Value> = clrs
        .iter()
        .skip_while(|chunk| chunk.id != *b"ocsp")
        .nth(1)
        .filter(|chunk| chunk.id == *b"Utf8")
        .and_then(|chunk| serde_json::from_str(&chunk.text()).ok());
    let profile_name = profile
        .as_ref()
        .and_then(|p| p.get("baseColorProfile")?.get("colorProfileName")?.as_str())
        .map(str::to_string);
    // Type 3 is an OCIO space, whose config's own name is in the profile's
    // data as base64 JSON. A display and view pair has a second name and no
    // single space to give.
    let ocio = profile
        .as_ref()
        .filter(|p| p.get("baseProfileType").and_then(serde_json::Value::as_u64) == Some(3))
        .and_then(|p| p.get("baseColorProfile")?.get("colorProfileData")?.as_str())
        .and_then(base64)
        .and_then(|data| serde_json::from_slice::<serde_json::Value>(&data).ok());
    let colour_space = ocio
        .as_ref()
        .filter(|data| data.get("colorSpace2").is_none())
        .and_then(|data| data.get("colorSpace1")?.as_str())
        .map(str::to_string);
    // An ICC profile chosen in place of the file's own sets `apid`, which is
    // all FF otherwise.
    let icc = clrs
        .iter()
        .find(|chunk| chunk.id == *b"apid")
        .is_some_and(|chunk| chunk.body.iter().any(|byte| *byte != 0xFF));
    // sRGB is what After Effects gives a file with no profile of its own, and
    // what Lumit assumes anyway.
    let colour_profile = if icc || (ocio.is_some() && colour_space.is_none()) {
        profile_name.filter(|name| !name.starts_with("sRGB"))
    } else {
        None
    };
    // A solid or a placeholder has no file to read, and a placeholder's
    // settings would stick to the file it's later relinked to.
    let file = solid.is_none() && placeholder.is_none();

    Item {
        id: Some(id),
        name,
        parent_id,
        kind: Some(kind.to_string()),
        path,
        is_placeholder: placeholder.map(|_| true),
        is_missing: (kind == "footage" && placeholder.is_none()).then_some(missing),
        colour,
        is_sequence: is_sequence.then_some(true),
        sequence_prefix: run_names.first().cloned(),
        sequence_suffix: run_names.get(1).cloned(),
        width: settings
            .and_then(|chunk| u16_at(chunk.body, 32))
            .map(u32::from),
        height: settings
            .and_then(|chunk| u16_at(chunk.body, 36))
            .map(u32::from),
        fps,
        native_fps,
        fps_override,
        pixel_aspect,
        alpha: alpha.map(str::to_string),
        premul_colour,
        invert_alpha: u8_at(body, 69).map(|flags| bit(flags, 1)),
        loop_count: u32_at(body, 126).map(i64::from),
        fields: settings.map(|_| fields.to_string()),
        remove_pulldown,
        high_quality_fields: u8_at(body, 159).map(|flags| bit(flags, 0)),
        linear_light: linear_light.filter(|_| file),
        preserve_rgb: (file && preserve_rgb).then_some(true),
        colour_space: colour_space.filter(|_| file),
        colour_profile: colour_profile.filter(|_| file),
        ..Item::default()
    }
}

/// A footage item's alias record — `LIST Als2` ▸ `alas` — parsed, or `None`
/// when the item has none (a solid, a placeholder, or a record this build
/// cannot read).
///
/// The record is JSON rather than a Mac alias blob on both platforms, so it is
/// read as JSON: it names the file (`fullpath`) and whether the item points at
/// a folder rather than a file (`target_is_folder`, which is how an image
/// sequence says so). Anything else in there — the ascend counts, the server
/// name — is After Effects' own relative-path bookkeeping and Lumit does its
/// own.
fn alias_record(within: &[Chunk<'_>]) -> Option<serde_json::Value> {
    let alias = within
        .iter()
        .find(|chunk| chunk.is_list(b"Als2"))?
        .children()
        .ok()
        .find(|chunk| chunk.id == *b"alas")?
        .text();
    serde_json::from_str(&alias).ok()
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0_u32, 0_u32);
    for c in text.bytes().filter(|c| *c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// The last component of a path written on **either** platform's separator —
/// `std::path` cannot be used, because a Windows path read on macOS has no
/// separator at all as far as it is concerned, and the whole path would become
/// the name.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The rasters a layer's property tree is read against: the composition the
/// layer sits in, and every composition's own size — because a precomp layer's
/// source size is the size of the comp it points at, and a comp's item row does
/// not carry one.
#[derive(Clone, Copy)]
struct Rasters<'a> {
    comp: (f64, f64),
    by_comp_id: &'a HashMap<i64, (f64, f64)>,
    effects: &'a props::Definitions,
}

/// A composition's settings and its layer stack.
///
/// Only `LIST:Layr` children are layers. A comp also holds `DLay`, `SLay` and
/// `CLay` — the viewer's own default, side and custom view cameras — and
/// `SecL`, a hidden layer whose only job is to carry the comp's markers. All
/// four are layer-shaped and none of them is a layer, so reading "every layer
/// record in the comp" would import eleven phantom rows per composition.
fn read_comp(
    id: i64,
    entry: &Chunk<'_>,
    items: &[Item],
    by_id: &HashMap<i64, usize>,
    by_comp_id: &HashMap<i64, (f64, f64)>,
    effects: &props::Definitions,
    skipped: &mut Vec<Unreadable>,
) -> Comp {
    let inside: Vec<Chunk<'_>> = entry.children().ok().collect();
    let name = items
        .get(by_id.get(&id).copied().unwrap_or(usize::MAX))
        .and_then(|item| item.name.clone())
        .unwrap_or_else(|| format!("item {id}"));

    let renderer = inside
        .iter()
        .find(|chunk| chunk.is_list(b"PRin"))
        .and_then(|chunk| chunk.children().ok().find(|c| c.id == *b"prin"))
        .and_then(|chunk| chunk.body.get(4..52))
        .map(|raw| enums::renderer(&text_of(raw)));

    let mut comp = Comp {
        id: Some(id),
        renderer,
        ..Comp::default()
    };

    match inside.iter().find(|chunk| chunk.id == *b"cdta") {
        Some(chunk) => read_settings(chunk.body, &mut comp),
        None => skipped.push(skip(&name, "cdta", "the comp settings record is missing")),
    }

    let records: Vec<Chunk<'_>> = inside
        .iter()
        .filter(|chunk| chunk.is_list(b"Layr"))
        .copied()
        .collect();

    // A layer's parent and its matte are both stored as another layer's id, so
    // the whole stack's ids have to be known before any one layer is read.
    let indices: HashMap<u32, u32> = records
        .iter()
        .enumerate()
        .filter_map(|(position, record)| {
            let descriptor = record.children().ok().find(|c| c.id == *b"ldta")?;
            let layer_id = u32_at(descriptor.body, 0)?;
            Some((
                layer_id,
                u32::try_from(position).unwrap_or(0).saturating_add(1),
            ))
        })
        .collect();

    // Keyframe times are counted in the comp's own internal timebase, and the
    // property trees below need it before any layer is read.
    let timebase = inside
        .iter()
        .find(|chunk| chunk.id == *b"cdta")
        .and_then(|chunk| u32_at(chunk.body, 8))
        .map_or(1.0, f64::from);
    let size = (
        f64::from(comp.width.unwrap_or_default()),
        f64::from(comp.height.unwrap_or_default()),
    );
    let rasters = Rasters {
        comp: size,
        by_comp_id,
        effects,
    };

    for (position, record) in records.iter().enumerate() {
        let index = u32::try_from(position).unwrap_or(0).saturating_add(1);
        match read_layer(index, record, items, by_id, &indices, timebase, rasters) {
            Some((layer, mut rows)) => {
                comp.layers.push(layer);
                for row in &mut rows {
                    row.comp = Some(name.clone());
                }
                skipped.append(&mut rows);
            }
            None => skipped.push(skip(&name, "ldta", "a layer record could not be read")),
        }
    }

    // A comp's markers are not in `cdta` at all: After Effects keeps them on a
    // hidden `SecL` layer that exists for exactly that purpose.
    comp.markers = inside
        .iter()
        .find(|chunk| chunk.is_list(b"SecL"))
        .and_then(|secret| secret.children().ok().find(|chunk| chunk.is_list(b"tdgp")))
        .map(|group| props::read_markers(&group, props::Ctx::for_comp(timebase, size)))
        .unwrap_or_default();

    comp.essential = essential::read(&inside, &indices);

    // Being *used* as somebody's matte is the one thing a layer cannot say
    // about itself: it is a fact about whoever points at it, so it is filled in
    // once the whole stack is read. Camera and light layers have no matte block
    // at all, and must not gain one here.
    let used: Vec<u32> = comp
        .layers
        .iter()
        .filter_map(|layer| layer.matte.as_ref().and_then(|matte| matte.layer_index))
        .collect();
    for layer in &mut comp.layers {
        let index = layer.index;
        if let Some(matte) = layer.matte.as_mut() {
            if matte.kind.is_some() {
                matte.is_track_matte = Some(index.is_some_and(|index| used.contains(&index)));
            }
        }
    }

    comp
}

/// The `cdta` record — 204 bytes of fixed layout, every offset below proven
/// against the golden capture (docs/impl/ae-import.md §7 carries the map).
fn read_settings(body: &[u8], comp: &mut Comp) {
    comp.width = u16_at(body, 140).map(u32::from);
    comp.height = u16_at(body, 142).map(u32::from);
    comp.par = match (u32_at(body, 144), u32_at(body, 148)) {
        (Some(top), Some(bottom)) if bottom != 0 => Some(f64::from(top) / f64::from(bottom)),
        _ => None,
    };
    // The frame rate is an integer plus a fraction in 1/65536ths, which is how
    // 23.976 survives as itself rather than as a rounding.
    comp.fps = match (u16_at(body, 156), u16_at(body, 158)) {
        (Some(whole), Some(fraction)) => Some(f64::from(whole) + f64::from(fraction) / 65536.0_f64),
        _ => None,
    };
    comp.duration = rational_at(body, 44, 48);
    comp.start = rational_at(body, 164, 168);
    comp.bg_colour = match (u8_at(body, 52), u8_at(body, 53), u8_at(body, 54)) {
        (Some(r), Some(g), Some(b)) => Some(vec![
            f64::from(r) / 255.0,
            f64::from(g) / 255.0,
            f64::from(b) / 255.0,
        ]),
        _ => None,
    };

    let flags = u8_at(body, 139).unwrap_or_default();
    comp.motion_blur = Some(MotionBlur {
        enabled: Some(bit(flags, 3)),
        shutter_angle: u16_at(body, 174).map(f64::from),
        shutter_phase: i32_at(body, 180).map(f64::from),
        samples: i32_at(body, 200).map(|value| value.unsigned_abs()),
        adaptive_limit: i32_at(body, 196).map(|value| value.unsigned_abs()),
    });
    comp.preserve_nested_fps = Some(bit(flags, 5));
    comp.preserve_nested_resolution = Some(bit(flags, 7));
}

fn layer_timebase(timebase: f64, stretch: f64) -> f64 {
    let longer = (stretch.abs() * 65536.0).round() / 65536.0;
    if longer > 1.0 {
        (timebase * longer).floor().min(115_200.0)
    } else {
        timebase
    }
}

/// One layer, out of its `ldta` record plus the name chunk beside it.
///
/// Returns `None` only when the record is missing or too short to read at all,
/// which the caller turns into a skipped-chunk row; otherwise the layer and
/// whatever its property tree could not read.
fn read_layer(
    index: u32,
    record: &Chunk<'_>,
    items: &[Item],
    by_id: &HashMap<i64, usize>,
    indices: &HashMap<u32, u32>,
    timebase: f64,
    rasters: Rasters<'_>,
) -> Option<(Layer, Vec<Unreadable>)> {
    let comp_size = rasters.comp;
    let inside: Vec<Chunk<'_>> = record.children().ok().collect();
    let descriptor = inside.iter().find(|chunk| chunk.id == *b"ldta")?;
    let d = descriptor.body;
    // 132 bytes reaches the layer type and the parent id; the matte reference
    // at 160 is younger than the record (After Effects 23) and is read only
    // when it is there.
    if d.len() < 136 {
        return None;
    }

    let flags_name = u8_at(d, 37).unwrap_or_default();
    let flags_rig = u8_at(d, 38).unwrap_or_default();
    let flags_switch = u8_at(d, 39).unwrap_or_default();
    let transfer = u8_at(d, 103).unwrap_or_default();

    let source_id = u32_at(d, 40)
        .filter(|id| *id != 0 && *id != u32::MAX)
        .map(i64::from);
    let source = source_id
        .and_then(|id| by_id.get(&id))
        .and_then(|index| items.get(*index));

    let type_code = u32::from(u8_at(d, 131).unwrap_or_default());
    let is_null = bit(flags_rig, 7);
    let is_adjustment = bit(flags_rig, 1);
    // A null and an adjustment layer are both backed by a solid item, so the
    // layer's own switch has to win over its source or a rig's null imports as
    // the white card it is made of (docs/impl/ae-import.md §5).
    let kind = if type_code == 0 && is_null {
        "null".to_string()
    } else if type_code == 0 && is_adjustment {
        "adjustment".to_string()
    } else if type_code == 0 {
        match source.and_then(|item| item.kind.as_deref()) {
            Some("comp") => "precomp".to_string(),
            Some("solid") => "solid".to_string(),
            _ => "footage".to_string(),
        }
    } else {
        enums::layer_kind(type_code)
    };
    let is_rig = kind == "camera" || kind == "light";

    // The name is the `Utf8` chunk beside the record when there is one, the
    // 32-byte name inside the record when the file put it there, and otherwise
    // the source item's name — which is what After Effects displays for a layer
    // nobody has renamed.
    let name = inside
        .iter()
        .find(|chunk| chunk.id == *b"Utf8")
        .map(|chunk| chunk.text())
        .filter(|name| !name.is_empty())
        .or_else(|| d.get(64..96).map(text_of).filter(|name| !name.is_empty()))
        .or_else(|| source.and_then(|item| item.name.clone()));

    // Stretch is stored as the ratio it is, not as the percentage scripting
    // reports. The in and out points are stored **on the layer's own clock and
    // unstretched** — the same convention the keyframe times use ([`props`]'s
    // `time_of`) — while scripting reports them on the comp's, so the layer's
    // start is added rather than pivoted about: `start + raw × stretch`. At a
    // negative stretch the two ends come back the other way round, which is a
    // swap, not a repair (docs/impl/ae-import.md §7.1).
    let stretch_top = i32_at(d, 8).unwrap_or(1);
    let stretch_bottom = u32_at(d, 108).unwrap_or(1);
    let stretch = if stretch_bottom == 0 {
        0.0
    } else {
        f64::from(stretch_top) / f64::from(stretch_bottom)
    };
    let start_time = rational_at(d, 12, 16).unwrap_or_default();
    let stretched = |dividend: usize, divisor: usize| {
        rational_at(d, dividend, divisor).map(|raw| start_time + raw * stretch)
    };

    let matte = if is_rig {
        Matte::default()
    } else {
        Matte {
            kind: u8_at(d, 107).map(|code| enums::matte(u32::from(code))),
            layer_index: u32_at(d, 160)
                .filter(|id| *id != 0)
                .and_then(|id| indices.get(&id).copied()),
            is_track_matte: None,
        }
    };

    let switches = if is_rig {
        // A camera and a light have no video, audio, quality, frame blending or
        // effects of their own, and the scripting DOM does not offer those
        // switches on them — so the capture must not either.
        Switches {
            enabled: Some(bit(flags_switch, 0)),
            solo: Some(bit(flags_rig, 3)),
            lock: Some(bit(flags_switch, 5)),
            shy: Some(bit(flags_switch, 6)),
            adjustment: Some(is_adjustment),
            ..Switches::default()
        }
    } else {
        Switches {
            enabled: Some(bit(flags_switch, 0)),
            audio: Some(bit(flags_switch, 1)),
            solo: Some(bit(flags_rig, 3)),
            lock: Some(bit(flags_switch, 5)),
            shy: Some(bit(flags_switch, 6)),
            quality: u16_at(d, 4).map(|code| enums::quality(u32::from(code))),
            motion_blur: Some(bit(flags_switch, 3)),
            adjustment: Some(is_adjustment),
            three_d: Some(bit(flags_rig, 2)),
            collapse: Some(bit(flags_switch, 7)),
            frame_blending: Some(enums::frame_blending(
                bit(flags_switch, 4),
                bit(flags_name, 2),
            )),
            guide: Some(bit(flags_name, 1)),
            effects_active: Some(bit(flags_switch, 2)),
        }
    };

    // The property tree hangs off the layer's own `LIST tdgp`. Everything it
    // needs to put values back into the DOM's units — the comp's size, the
    // layer's source size, whether it has one at all, and where its clock
    // starts — is settled by now.
    let source_size = source
        .map(|item| match item.kind.as_deref() {
            // A comp's item row carries no size; its own settings record does.
            Some("comp") => source_id
                .and_then(|id| rasters.by_comp_id.get(&id))
                .copied()
                .unwrap_or(comp_size),
            _ => (
                f64::from(item.width.unwrap_or_default()),
                f64::from(item.height.unwrap_or_default()),
            ),
        })
        .unwrap_or(comp_size);
    let rows = inside.iter().find(|c| c.is_list(b"tdgp"));
    let masks = rows.map(props::mask_ids).unwrap_or_default();
    let ctx = props::Ctx {
        params: None,
        effects: Some(rasters.effects),
        timebase: layer_timebase(timebase, stretch),
        stretch: Some(stretch).filter(|s| *s != 0.0).unwrap_or(1.0),
        comp: comp_size,
        layer: source_size,
        has_source: source.is_some(),
        adjustment: is_adjustment,
        start: start_time,
        in_effect: false,
        layers: Some(indices),
        masks: Some(&masks),
    };
    let (mut properties, markers, mut rows) = match rows {
        Some(group) => {
            let read = props::read_group(group, ctx);
            (
                read.properties,
                props::read_markers(group, ctx),
                read.skipped,
            )
        }
        None => (Vec::new(), Vec::new(), Vec::new()),
    };
    if is_rig {
        place_rig_at_defaults(&mut properties, kind == "camera", comp_size);
    } else {
        place_at_defaults(&mut properties, ctx, kind != "null");
    }
    let layer_name = name.clone().unwrap_or_else(|| format!("layer {index}"));
    for row in &mut rows {
        row.layer = Some(layer_name.clone());
    }

    Some((
        Layer {
            index: Some(index),
            name,
            kind: Some(kind.clone()),
            source_id,
            in_point: stretched(20, 24),
            out_point: stretched(28, 32),
            start_time: Some(start_time),
            stretch: Some(stretch * 100.0),
            parent_index: u32_at(d, 132)
                .filter(|id| *id != 0)
                .and_then(|id| indices.get(&id).copied()),
            label: u8_at(d, 61).map(u32::from),
            blend: (!is_rig).then(|| {
                enums::blend(
                    u32::from(u8_at(d, 99).unwrap_or_default()),
                    bit(transfer, 1),
                )
            }),
            preserve_transparency: (!is_rig).then(|| bit(transfer, 0)),
            auto_orient: Some(enums::auto_orient(
                bit(flags_rig, 0),
                (bit(flags_rig, 6) || bit(flags_rig, 5)) && bit(flags_rig, 2),
                bit(flags_name, 4) && bit(flags_name, 3),
            )),
            light_type: (kind == "light")
                .then(|| enums::light_type(u32::from(u8_at(d, 139).unwrap_or_default()))),
            matte: Some(matte),
            switches: Some(switches),
            markers,
            time_remap_enabled: (!is_rig).then(|| time_remap_enabled(&inside)),
            properties,
        },
        rows,
    ))
}

/// The two placing properties After Effects does not default to zero, written
/// in where the file left them out.
///
/// The module's opening rule — an `.aep` stores only what is *not* at its
/// default — is harmless for everything whose default is zero, and quietly
/// wrong for the two that place the layer: **Position starts at the centre of
/// the composition and the Anchor Point at the centre of the layer's own
/// source**. Read as (0, 0) instead, a layer nobody moved pins its top-left
/// corner to the top-left of the frame, and every scale and rotation on it
/// pivots from that corner. So the defaults are put back here, where the comp's
/// size and the source's size are both already in hand, rather than guessed at
/// downstream where neither is.
///
/// Three kinds of layer keep the **zero** anchor, which is After Effects' own
/// default for them: a shape, a text layer, and a null. None of the three draws
/// a source rectangle — a shape and a text layer are drawn around their own
/// origin, and a null is a handle with nothing in it (the 100×100 solid behind
/// it is plumbing, not a picture) — so there is nothing to centre on.
fn place_at_defaults(properties: &mut [Property], ctx: props::Ctx<'_>, centre_anchor: bool) {
    let Some(group) = properties
        .iter_mut()
        .find(|node| node.match_name.as_deref() == Some("ADBE Transform Group"))
        .and_then(|node| node.group.as_mut())
    else {
        return;
    };
    let mut centre = |match_name: &str, (width, height): (f64, f64)| {
        if group
            .iter()
            .any(|node| node.match_name.as_deref() == Some(match_name))
        {
            return;
        }
        // Scripting reports both as three-dimensional whatever the layer's own
        // 3D switch says, so the depth is present and zero.
        group.push(Property {
            match_name: Some(match_name.to_string()),
            value_type: Some("point3".to_string()),
            value: Some(serde_json::json!([width / 2.0, height / 2.0, 0.0])),
            ..Property::default()
        });
    };
    centre("ADBE Position", ctx.comp);
    if ctx.has_source && centre_anchor {
        centre("ADBE Anchor Point", ctx.layer);
    }
}

fn place_rig_at_defaults(properties: &mut Vec<Property>, camera: bool, comp: (f64, f64)) {
    const VIEW_OF_50MM: f64 = 0.720_000_000_018_732_2;
    let (across, down) = (comp.0 / 2.0, comp.1 / 2.0);
    let far = comp.0 / VIEW_OF_50MM;
    let mut put = |group: &str, name: &str, value: serde_json::Value| {
        let at = (properties.iter())
            .position(|node| node.match_name.as_deref() == Some(group))
            .unwrap_or_else(|| {
                properties.push(Property {
                    match_name: Some(group.to_string()),
                    ..Property::default()
                });
                properties.len() - 1
            });
        let rows = properties[at].group.get_or_insert_with(Vec::new);
        if let Some(row) = rows
            .iter()
            .find(|row| row.match_name.as_deref() == Some(name))
        {
            let first = row
                .keyframes
                .as_ref()
                .and_then(|keys| keys.first()?.v.clone());
            return first.or_else(|| row.value.clone());
        }
        rows.push(Property {
            match_name: Some(name.to_string()),
            value_type: Some(if value.is_array() { "point3" } else { "float" }.to_string()),
            value: Some(value),
            ..Property::default()
        });
        None
    };
    let transform = "ADBE Transform Group";
    put(
        transform,
        "ADBE Anchor Point",
        serde_json::json!([across, down, 0.0]),
    );
    let eye = if camera {
        let options = "ADBE Camera Options Group";
        put(
            options,
            "ADBE Camera Focus Distance",
            serde_json::json!(far),
        );
        let zoom = put(options, "ADBE Camera Zoom", serde_json::json!(far));
        [across, down, -zoom.and_then(|v| v.as_f64()).unwrap_or(far)]
    } else {
        [across + 0.03 * far, down - 0.03 * far, far / -4.0]
    };
    put(transform, "ADBE Position", serde_json::json!(eye));
}

/// Whether the layer's Time Remap is switched on.
///
/// Kept below the layer reader on purpose: it is the one place phase A touches
/// the property system at all.
///
/// This one fact does not live in the layer record: scripting reports it as
/// "the `ADBE Time Remapping` property is animated", and that flag sits in the
/// property's own metadata record. So it is read from the one place the
/// property system is unavoidable — the layer's root group, where match names
/// arrive as `tdmn` chunks each followed by the node they name.
fn time_remap_enabled(inside: &[Chunk<'_>]) -> bool {
    let Some(group) = inside.iter().find(|chunk| chunk.is_list(b"tdgp")) else {
        return false;
    };
    let mut named = false;
    for child in group.children().ok() {
        if child.id == *b"tdmn" {
            named = child.text() == "ADBE Time Remapping";
        } else if named && child.is_list(b"tdbs") {
            return child
                .children()
                .ok()
                .find(|chunk| chunk.id == *b"tdb4")
                .and_then(|chunk| u8_at(chunk.body, 68))
                .is_some_and(|animated| animated != 0);
        }
    }
    false
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// A chunk: name, big-endian size, body, and a pad byte when the body is
    /// odd.
    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(body);
        if body.len() % 2 == 1 {
            out.push(0);
        }
        out
    }

    fn list(list_type: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut inner = list_type.to_vec();
        inner.extend_from_slice(body);
        chunk(b"LIST", &inner)
    }

    fn file(body: &[u8]) -> Vec<u8> {
        let mut out = b"RIFX".to_vec();
        out.extend_from_slice(&((body.len() + 4) as u32).to_be_bytes());
        out.extend_from_slice(b"Egg!");
        out.extend_from_slice(body);
        out
    }

    /// An item descriptor: type at 0, id at 16, in a body long enough to hold
    /// both.
    fn idta(kind: u16, id: u32) -> Vec<u8> {
        let mut body = vec![0_u8; 84];
        body.splice(0..2, kind.to_be_bytes());
        body.splice(16..20, id.to_be_bytes());
        chunk(b"idta", &body)
    }

    fn footage_item(id: u32, path: &str, missing: u8, asset: &[u8]) -> Vec<u8> {
        let mut sspc = vec![0_u8; 222];
        sspc.splice(32..34, 1920_u16.to_be_bytes());
        sspc.splice(36..38, 1080_u16.to_be_bytes());
        sspc[115] = missing;

        let alias = format!(
            r#"{{"ascendcount_base":1,"fullpath":{},"platform":1,"target_is_folder":false}}"#,
            serde_json::Value::String(path.to_string())
        );

        let mut pin = chunk(b"sspc", &sspc);
        pin.extend(chunk(b"Utf8", b""));
        pin.extend(list(b"Als2", &chunk(b"alas", alias.as_bytes())));
        pin.extend(asset.to_vec());

        let mut item = idta(enums::ITEM_FOOTAGE, id);
        item.extend(chunk(b"Utf8", b""));
        item.extend(list(b"Pin ", &pin));
        item
    }

    /// **A footage item arrives with its file's name and its file's path.**
    ///
    /// The bug this pins: After Effects stores *nothing* for the name of an
    /// item nobody renamed — it shows the file's name instead — and the path
    /// is not in the item at all but in the alias record beside it. Reading
    /// neither gave every imported clip a blank row in the Project panel and
    /// no file to point at, which also left relinking with nothing to match a
    /// sibling by.
    #[test]
    fn a_footage_item_takes_its_name_and_its_path_from_the_file() {
        let path = r"C:\Shoot\Day 1\clip.mov";
        let bytes = file(&list(
            b"Fold",
            &list(
                b"Item",
                &footage_item(3, path, 0, &chunk(b"opti", b"MOoV\0\0")),
            ),
        ));

        let parsed = parse_capture(&bytes).expect("the walk survives");
        let item = &parsed.capture.items[0];
        assert_eq!(item.kind.as_deref(), Some("footage"));
        assert_eq!(item.name.as_deref(), Some("clip.mov"));
        assert_eq!(item.path.as_deref(), Some(path));
        assert_eq!(item.is_missing, Some(false));
        assert_eq!(item.is_placeholder, None);
        assert_eq!((item.width, item.height), (Some(1920), Some(1080)));
    }

    /// **A clip conformed to another rate in After Effects keeps that rate.**
    ///
    /// The source settings are the bytes After Effects saved for a 30 fps clip
    /// conformed to 24. Opening the project without them put every layer cut
    /// from the clip on the wrong frames.
    #[test]
    fn a_conformed_clip_keeps_its_rate() {
        let hex = concat!(
            "000000000000000000000000000000000000000000004d4f6f56000000000000",
            "01e00000010e000003850000001e000000000000001e00000000001e00000018",
            "0101000000000000000300000000000100000000000000000000000000000000",
            "00030004000200000000000000000000080000000000e5a929220000000c0000",
            "0001000000000000000000010000000100000000001800000018000000000008",
            "40e77000000000000000000000000000000000000000000000000000ffffffff",
            "ffffffff000000010002000000000000000ad48401000000000000000000",
        );
        let sspc: Vec<u8> = (0..hex.len())
            .step_by(2)
            .filter_map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok())
            .collect();
        let alias = r#"{"fullpath":"C:\clip.mov","target_is_folder":false}"#;
        let mut pin = chunk(b"sspc", &sspc);
        pin.extend(list(b"Als2", &chunk(b"alas", alias.as_bytes())));
        let mut item = idta(enums::ITEM_FOOTAGE, 3);
        item.extend(chunk(b"Utf8", b""));
        item.extend(list(b"Pin ", &pin));

        let parsed =
            parse_capture(&file(&list(b"Fold", &list(b"Item", &item)))).expect("the walk survives");
        let found = &parsed.capture.items[0];
        assert_eq!(
            (found.native_fps, found.fps_override),
            (Some(30.0), Some(24.0))
        );

        let (doc, _) = crate::map::map_capture(&parsed.capture);
        let footage = doc
            .items
            .iter()
            .find_map(|item| match item {
                lumit_core::model::ProjectItem::Footage(footage) => Some(footage),
                _ => None,
            })
            .expect("the clip imports");
        assert_eq!(
            footage.interpretation.frame_rate,
            lumit_core::time::FrameRate::new(24, 1).ok()
        );
    }

    fn ldta(divisor: u32, start: i32, in_point: i32, out_point: i32) -> Vec<u8> {
        let mut body = vec![0_u8; 164];
        let mut put = |at: usize, value: i32| {
            body.splice(at..at + 4, value.to_be_bytes());
        };
        put(8, 1); // stretch dividend
        put(12, start);
        put(16, divisor as i32);
        put(20, in_point);
        put(24, divisor as i32);
        put(28, out_point);
        put(32, divisor as i32);
        put(108, 1); // stretch divisor
        chunk(b"ldta", &body)
    }

    fn comp_with(id: u32, name: &[u8], layers: &[Vec<u8>]) -> Vec<u8> {
        let mut comp = idta(ITEM_COMP_KIND, id);
        comp.extend(chunk(b"Utf8", name));
        comp.extend(chunk(b"cdta", &[0; 204]));
        for layer in layers {
            comp.extend(list(b"Layr", layer));
        }
        file(&list(b"Fold", &list(b"Item", &comp)))
    }

    /// **A layer dragged along the timeline keeps its place.**
    ///
    /// The file counts a layer's in and out points on the layer's *own* clock,
    /// the same way it counts keyframe times, so the layer's start is what
    /// puts them back on the comp's. Reading them as comp times instead puts
    /// every dragged layer's bar at the origin — which is a project that opens
    /// with its assembling comps transparent at almost every frame, because
    /// each clip sits at 0 rather than where it was cut.
    #[test]
    fn a_layers_in_and_out_are_counted_from_its_own_start() {
        let bytes = comp_with(3, b"Clips", &[ldta(1000, 2400, 0, 2480)]);
        let parsed = parse_capture(&bytes).expect("the walk survives");
        let layer = &parsed.capture.comps[0].layers[0];
        assert_eq!(layer.start_time, Some(2.4));
        assert_eq!(layer.in_point, Some(2.4), "the bar begins where it was cut");
        assert_eq!(layer.out_point, Some(4.88));
    }

    /// **An image sequence is read from the two things After Effects says
    /// about it, and a single file from neither.**
    ///
    /// Both signals here were taken off a real project (the golden fixture has
    /// no file footage in it, which is why the rest of the interpretation is
    /// still owed one): the alias targets a folder, and two `Utf8` chunks
    /// carrying the name either side of the frame number sit between the alias
    /// list and the asset record. A single file's `Pin ` has neither, which is
    /// what the second half of this asserts — a plain clip must not come in as
    /// a sequence pointing at its own folder.
    #[test]
    fn a_folder_targeting_alias_and_its_two_names_make_an_image_sequence() {
        let alias = br#"{"fullpath":"C:\\Clips\\Cine3\\Depth","target_is_folder":true}"#;
        let mut pin = chunk(b"sspc", &[0; 222]);
        pin.extend(chunk(b"Utf8", b""));
        pin.extend(list(b"Als2", &chunk(b"alas", alias)));
        pin.extend(chunk(b"Utf8", b"Depth"));
        pin.extend(chunk(b"Utf8", b"_depth.exr"));
        pin.extend(chunk(b"opti", b"oEXR"));
        let mut item = idta(ITEM_FOOTAGE_KIND, 11);
        item.extend(chunk(b"Utf8", b""));
        item.extend(list(b"Pin ", &pin));
        let bytes = file(&list(b"Fold", &list(b"Item", &item)));

        let item = &parse_capture(&bytes)
            .expect("the walk survives")
            .capture
            .items[0];
        assert_eq!(item.is_sequence, Some(true));
        assert_eq!(item.sequence_prefix.as_deref(), Some("Depth"));
        assert_eq!(item.sequence_suffix.as_deref(), Some("_depth.exr"));
        assert_eq!(item.path.as_deref(), Some(r"C:\Clips\Cine3\Depth"));

        let alias = br#"{"fullpath":"C:\\Clips\\Cine3\\World.avi"}"#;
        let mut pin = chunk(b"sspc", &[0; 222]);
        pin.extend(chunk(b"Utf8", b""));
        pin.extend(list(b"Als2", &chunk(b"alas", alias)));
        pin.extend(chunk(b"opti", b"AVIV"));
        let mut item = idta(ITEM_FOOTAGE_KIND, 12);
        item.extend(chunk(b"Utf8", b""));
        item.extend(list(b"Pin ", &pin));
        let bytes = file(&list(b"Fold", &list(b"Item", &item)));

        let item = &parse_capture(&bytes)
            .expect("the walk survives")
            .capture
            .items[0];
        assert_eq!(item.is_sequence, None);
        assert_eq!(item.sequence_prefix, None);
    }

    fn project_with_every_kind_of_item() -> Vec<u8> {
        let mut folder = idta(ITEM_FOLDER_KIND, 1);
        folder.extend(chunk(b"Utf8", b"Shots"));
        folder.extend(list(
            b"Sfdr",
            &list(
                b"Item",
                &footage_item(2, r"C:\Shoot\clip.mov", 1, &chunk(b"opti", b"MOoV\0\0")),
            ),
        ));

        let plate = footage_item(3, "/media/plate.exr", 0, &chunk(b"opti", b"oEXR\0\0"));

        let mut placeholder_asset = vec![0_u8; 10];
        placeholder_asset.splice(4..6, 2_u16.to_be_bytes());
        placeholder_asset.extend_from_slice(b"Original Source Deleted\0");
        let placeholder = footage_item(4, "", 1, &chunk(b"opti", &placeholder_asset));

        let mut solid_asset = b"Soli".to_vec();
        solid_asset.resize(26, 0);
        solid_asset.extend_from_slice(b"White Solid\0");
        let solid = footage_item(5, "", 0, &chunk(b"opti", &solid_asset));

        let mut comp = idta(ITEM_COMP_KIND, 6);
        comp.extend(chunk(b"Utf8", b"Main"));
        comp.extend(chunk(b"cdta", &[0; 204]));
        comp.extend(list(b"Layr", &ldta(1000, 0, 0, 2000)));

        let mut items = list(b"Item", &folder);
        items.extend(list(b"Item", &plate));
        items.extend(list(b"Item", &placeholder));
        items.extend(list(b"Item", &solid));
        items.extend(list(b"Item", &comp));
        let mut body = chunk(b"head", &[0; 20]);
        body.extend(list(b"Fold", &items));
        file(&body)
    }

    /// **A project whose item tree is broken still imports its footage
    /// references — and nothing else.**
    ///
    /// docs/11 §7's whole-file fallback. The `LIST Fold` every item hangs off
    /// is damaged the two ways the sweep damages things: its size word
    /// overwritten with an enormous one, which stops the root walk dead, and
    /// its name flipped, which turns the whole tree into one leaf the walk
    /// steps over. Either way `parse_capture` finds no tree; the fallback
    /// finds the three references by their signature — the clip nested in
    /// its folder, the plate at the root, the placeholder — with their names,
    /// paths and flags exactly as the whole read gives them. The solid and the
    /// comp are not references and do not come; no folder is invented for
    /// the clip that had one; and the parse says it took the fallback.
    #[test]
    fn a_broken_item_tree_still_imports_its_footage() {
        let whole = project_with_every_kind_of_item();
        let intact = parse_capture(&whole).expect("the intact project parses");
        assert_eq!(intact.capture.items.len(), 6);
        assert_eq!(intact.capture.comps.len(), 1);
        assert!(!intact.footage_only);

        // `RIFX` + size + `Egg!` is twelve bytes; the `head` chunk is 8 + 20;
        // then the folder's own `LIST` header.
        let fold_at = 12 + 8 + 20;
        assert_eq!(&whole[fold_at..fold_at + 4], b"LIST");
        assert_eq!(&whole[fold_at + 8..fold_at + 12], b"Fold");

        let mut size_broken = whole.clone();
        size_broken[fold_at + 4..fold_at + 8].copy_from_slice(&u32::MAX.to_be_bytes());
        let mut name_broken = whole.clone();
        name_broken[fold_at] ^= 0xFF;

        for (what, damaged) in [("size", &size_broken), ("name", &name_broken)] {
            assert_eq!(
                parse_capture(damaged).unwrap_err(),
                AepError::NoItemTree,
                "{what}: the whole read has no tree to walk"
            );
            let parsed = parse_capture_or_footage(damaged)
                .unwrap_or_else(|error| panic!("{what}: the fallback answers, not {error}"));
            assert!(parsed.footage_only, "{what}");
            assert!(parsed.capture.comps.is_empty(), "{what}: no comps");
            assert!(parsed.capture.project.is_none(), "{what}: no project block");
            assert!(
                parsed.skipped.is_empty(),
                "{what}: nothing to skip in a walk that did not run"
            );

            let items = &parsed.capture.items;
            assert_eq!(
                items.len(),
                3,
                "{what}: three references, no solid, no comp"
            );
            assert!(items
                .iter()
                .all(|item| item.kind.as_deref() == Some("footage")));
            assert!(
                items.iter().all(|item| item.parent_id.is_none()),
                "{what}: no folder invented"
            );
            assert!(items.iter().all(|layer| layer.colour.is_none()));

            let clip = &items[0];
            assert_eq!(clip.id, Some(2));
            assert_eq!(clip.name.as_deref(), Some("clip.mov"));
            assert_eq!(clip.path.as_deref(), Some(r"C:\Shoot\clip.mov"));
            assert_eq!(clip.is_missing, Some(true));
            assert_eq!(clip.is_placeholder, None);

            let plate = &items[1];
            assert_eq!(plate.id, Some(3));
            assert_eq!(plate.name.as_deref(), Some("plate.exr"));
            assert_eq!(plate.path.as_deref(), Some("/media/plate.exr"));
            assert_eq!(plate.is_missing, Some(false));
            assert_eq!((plate.width, plate.height), (Some(1920), Some(1080)));

            let placeholder = &items[2];
            assert_eq!(placeholder.id, Some(4));
            assert_eq!(placeholder.name.as_deref(), Some("Original Source Deleted"));
            assert_eq!(placeholder.is_placeholder, Some(true));
            assert_eq!(placeholder.path, None);

            for item in items {
                let same = intact
                    .capture
                    .items
                    .iter()
                    .find(|whole| whole.id == item.id)
                    .expect("the whole read has the item");
                assert_eq!(
                    Item {
                        parent_id: None,
                        ..same.clone()
                    },
                    *item,
                    "{what}: the carved item is the walked item minus its folder"
                );
            }
        }
    }

    #[test]
    fn a_camera_and_a_light_nobody_moved_stand_where_after_effects_puts_them() {
        let read = |properties: &[Property], group: &str, name: &str| {
            let of = |list: &[Property], name: &str| {
                let row = list.iter().find(|p| p.match_name.as_deref() == Some(name));
                row.cloned().expect("the row is there")
            };
            of(of(properties, group).children(), name)
                .value
                .expect("a value")
        };
        let mut camera = Vec::new();
        place_rig_at_defaults(&mut camera, true, (1920.0, 1080.0));
        let zoom = read(&camera, "ADBE Camera Options Group", "ADBE Camera Zoom");
        assert!((zoom.as_f64().expect("a number") - 2_666.666_666_6).abs() < 1e-5);
        let eye = read(&camera, "ADBE Transform Group", "ADBE Position");
        assert_eq!(
            (eye[0].as_f64(), eye[1].as_f64()),
            (Some(960.0), Some(540.0))
        );
        assert_eq!(eye[2].as_f64().map(|z| -z), zoom.as_f64());
        let mut light = Vec::new();
        place_rig_at_defaults(&mut light, false, (1920.0, 1080.0));
        let at = read(&light, "ADBE Transform Group", "ADBE Position");
        assert!((at[0].as_f64().expect("a number") - 1040.0).abs() < 1e-5);
    }

    /// **Rubbish is still refused, never imported as footage.**
    ///
    /// The fallback is for a project whose *structure* is gone, not for bytes
    /// that were never a project: zeros, noise, a header cut short, a
    /// container with nothing in it, and a container whose only `Item` has no
    /// descriptor all refuse through the new entry exactly as through the old
    /// one — the same error, so the notice the user sees does not change —
    /// and none of them becomes a capture of nothing.
    #[test]
    fn garbage_is_still_refused() {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let noise: Vec<u8> = (0..4096)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                (state >> 56) as u8
            })
            .collect();
        let empty_container = file(&chunk(b"head", &[0; 20]));
        let item_without_descriptor = file(&list(b"Item", &chunk(b"Utf8", b"clip.mov")));

        let cases: [(&str, &[u8]); 7] = [
            ("zeros", &[0; 512]),
            ("noise", &noise),
            ("nothing", &[]),
            ("a header cut short", b"RIFX\0\0"),
            ("a header and no more", b"RIFX\0\0\0\x04Egg!"),
            ("an empty container", &empty_container),
            ("an item with no descriptor", &item_without_descriptor),
        ];
        for (what, bytes) in cases {
            let refused = parse_capture(bytes).unwrap_err();
            let through_fallback = parse_capture_or_footage(bytes)
                .err()
                .unwrap_or_else(|| panic!("{what} must be refused, not imported as footage"));
            assert_eq!(
                through_fallback, refused,
                "{what}: the same refusal as before"
            );
        }
        assert!(matches!(
            parse_capture_or_footage(&[0; 512]).unwrap_err(),
            AepError::Container(RifxError::NotRifx)
        ));
        assert_eq!(
            parse_capture_or_footage(&empty_container).unwrap_err(),
            AepError::NoItemTree
        );
    }

    /// **A layer record too short to read is skipped, and the stack keeps
    /// going.**
    ///
    /// The `ldta` record grew across After Effects versions, and a damaged one
    /// is shorter still. Reading by offset into whatever is there would import
    /// a layer whose timing, parent and switches are all garbage — a project
    /// that opens and is wrong. The skip is loud instead.
    #[test]
    fn a_layer_record_too_short_to_read_is_skipped_rather_than_guessed() {
        let mut comp = idta(ITEM_COMP_KIND, 3);
        comp.extend(chunk(b"Utf8", b"Comp"));
        comp.extend(chunk(b"cdta", &[0; 204]));
        comp.extend(list(b"Layr", &chunk(b"ldta", &[0; 40])));
        let bytes = file(&list(b"Fold", &list(b"Item", &comp)));

        let parsed = parse_capture(&bytes).expect("the walk survives");
        assert!(parsed.capture.comps[0].layers.is_empty());
        assert_eq!(parsed.skipped.len(), 1);
        assert_eq!(parsed.skipped[0].path.as_deref(), Some("ldta"));
    }

    const ITEM_FOLDER_KIND: u16 = enums::ITEM_FOLDER;
    const ITEM_FOOTAGE_KIND: u16 = enums::ITEM_FOOTAGE;
    const ITEM_COMP_KIND: u16 = enums::ITEM_COMP;
}
