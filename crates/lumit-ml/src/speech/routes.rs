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
const TURBO: &str = "whisper-large-v3-turbo";
const WHISPER: &str = "whisper-small";
const QWEN: &[&str] = &[
    "zh", "en", "yue", "ar", "de", "fr", "es", "pt", "id", "it", "ko", "ru", "th", "vi", "ja",
    "tr", "hi", "ms", "nl", "sv", "da", "fi", "pl", "cs", "tl", "fa", "el", "hu", "mk", "ro",
];

/// The models that hear `language`, the best first. Whisper hears what no
/// other does, and anything else it knows once it is installed.
pub fn models(language: &str) -> Vec<&'static str> {
    let mut list = newer(language);
    if whisper(language) {
        let covered = !list.is_empty();
        list.extend(
            [TURBO, WHISPER]
                .into_iter()
                .filter(|id| !covered || store::pack(id).is_some_and(|p| !p.broken)),
        );
    }
    list
}

/// Whether the model `id` hears `language`, installed or not.
pub fn hears(id: &str, arch: &Arch, language: &str) -> bool {
    match arch {
        Arch::Whisper(_) => whisper(language),
        _ => newer(language).contains(&id),
    }
}

fn whisper(language: &str) -> bool {
    let mut codes = super::languages().iter().map(|(code, _)| *code);
    language != "yue" && (language.is_empty() || codes.any(|code| code == language))
}

fn newer(language: &str) -> Vec<&'static str> {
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
        _ if !super::supports_alignment(language) => &["native"],
        _ if newer(language).is_empty() => &["native", NEMO],
        _ => &[NEMO],
    }
}

pub fn compact(models: &[&'static str]) -> &'static str {
    match models.first().copied() {
        Some(FULL) => NANO,
        Some(LARGE) => SMALL,
        Some(TURBO) => WHISPER,
        other => other.unwrap_or_default(),
    }
}

pub fn native(model: &str) -> bool {
    !matches!(model, LARGE | SMALL)
}

pub(super) fn rank(id: &str, arch: &Arch, language: &str, choice: &str) -> Option<u8> {
    let id = match arch {
        Arch::Cohere { nano: true, .. } => NANO,
        Arch::Cohere { nano: false, .. } => FULL,
        Arch::GigaAm => GIGA,
        Arch::Parakeet => ORU,
        Arch::QwenLarge => LARGE,
        Arch::QwenSmall => SMALL,
        Arch::Whisper(_) if whisper(language) => id,
        _ => return None,
    };
    let list = models(language);
    let pos = list.iter().position(|&x| x == id).unwrap_or(list.len());
    if pos == list.len() && !matches!(arch, Arch::Whisper(_)) {
        return None;
    }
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn whisper_hears_what_nothing_newer_does_and_stays_once_installed() {
        let _serial = crate::test_support::serially();
        let root = tempfile::tempdir().unwrap();
        store::with_dir(Some(root.path().to_path_buf()));
        for (code, _) in super::super::languages() {
            let (models, timing) = (models(code), aligners(code));
            assert!(!models.is_empty() && !timing.is_empty(), "{code}");
            assert_eq!(timing[0] == "native", models[0] == TURBO, "{code}");
        }
        assert_eq!(models("he"), [TURBO, WHISPER]);
        assert_eq!(compact(&models("he")), WHISPER);
        assert!(!models("en").contains(&WHISPER) && !models("yue").contains(&TURBO));

        let whisper = Arch::Whisper(Box::default());
        let rank = |language, choice| rank(WHISPER, &whisper, language, choice);
        assert!(rank("ca", "auto").is_some() && rank("en", WHISPER).is_some());
        assert!(rank("en", "auto") < super::rank(GIGA, &Arch::GigaAm, "en", "auto"));
        assert_eq!(rank("en", NANO), None);
        assert_eq!(rank("yue", "auto"), None);
        store::with_dir(None);
    }
}
