use super::{parakeet, recogniser, store, Arch, MlError, Task};

const LARGE: &str = "qwen3-asr-1-7b";
const SMALL: &str = "qwen3-asr-0-6b";
const FULL: &str = "cohere-transcribe-2";
const NANO: &str = "cohere-transcribe-2-nano";
const GIGA: &str = "gigaam-v4";
const ORU: &str = "orukeet";
const NEMO: &str = "nemotron-align-v2";
const ULTRA: &str = "qwen3-align-ultra";
const OMNI: &str = "omni-align-300m";
const QWEN: &[&str] = &[
    "zh", "en", "yue", "ar", "de", "fr", "es", "pt", "id", "it", "ko", "ru", "th", "vi", "ja",
    "tr", "hi", "ms", "nl", "sv", "da", "fi", "pl", "cs", "tl", "fa", "el", "hu", "mk", "ro",
];

pub fn models(language: &str) -> Vec<&'static str> {
    let mut list = Vec::new();
    if language.is_empty() || recogniser::LANGUAGES.contains(&language) {
        list.extend([FULL, NANO]);
    }
    if language == "ru" {
        list.push(GIGA);
    }
    if parakeet::LANGUAGES.contains(&language) {
        list.push(ORU);
    }
    if QWEN.contains(&language) {
        list.extend([LARGE, SMALL]);
    }
    if language == "en" {
        list.push(GIGA);
    }
    list
}

pub fn aligners(language: &str) -> &'static [&'static str] {
    match language {
        "yue" => &[ULTRA],
        "mk" | "ms" | "fa" => &[OMNI],
        "zh" | "en" | "fr" | "de" | "it" | "ja" | "ko" | "pt" | "ru" | "es" => &[NEMO, ULTRA],
        "" => &[NEMO],
        _ if super::supports_alignment(language) => &[NEMO],
        _ => &[],
    }
}

pub fn compact(models: &[&'static str]) -> &'static str {
    match models.first().copied() {
        Some(FULL) => NANO,
        Some(LARGE) => SMALL,
        other => other.unwrap_or_default(),
    }
}

pub fn native(model: &str) -> bool {
    !matches!(model, LARGE | SMALL)
}

pub(super) fn rank(arch: &Arch, language: &str, choice: &str) -> Option<u8> {
    let id = match arch {
        Arch::Cohere { nano: true, .. } => NANO,
        Arch::Cohere { nano: false, .. } => FULL,
        Arch::GigaAm => GIGA,
        Arch::Parakeet => ORU,
        Arch::QwenLarge => LARGE,
        Arch::QwenSmall => SMALL,
        _ => return None,
    };
    let list = models(language);
    let pos = list.iter().position(|&x| x == id)?;
    let allowed = match choice {
        "" | "auto" => true,
        "full" => list.first() == Some(&id),
        "nano" => compact(&list) == id,
        _ => choice == id,
    };
    allowed.then_some(10 - pos as u8)
}

pub fn alignment(
    language: &str,
    choice: Option<&str>,
    pack: &store::Installed,
) -> Result<Option<store::Installed>, MlError> {
    let required = !native(&pack.manifest.id);
    let available = aligners(language);
    let selected = choice.filter(|v| !v.is_empty());
    let id = selected
        .or_else(|| available.first().copied())
        .unwrap_or("native");
    if id == "native" && !required {
        return Ok(None);
    }
    if !available.contains(&id) {
        return Err(MlError::Invalid("Unsupported word timing".into()));
    }
    let timing = timing_pack(id);
    if timing.is_none() && (required || selected.is_some()) {
        return Err(MlError::PackMissing(Task::Alignment));
    }
    Ok(timing)
}

fn timing_pack(id: &str) -> Option<store::Installed> {
    store::pack(id).filter(|p| {
        !p.broken
            && p.manifest
                .model
                .as_ref()
                .is_some_and(|m| m.task == Task::Alignment)
    })
}

pub fn correction(language: &str, choice: Option<&str>) -> Option<store::Installed> {
    let allowed = aligners(language);
    match choice {
        Some(id) if allowed.contains(&id) => timing_pack(id),
        None | Some("native") => allowed.iter().find_map(|id| timing_pack(id)),
        _ => None,
    }
}
