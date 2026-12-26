//! Which language some words are in, for the recognisers that write down what
//! they heard without saying what it was.
//!
//! Thread: any. Pure.

/// Words common in a language, and letters only it uses among these.
const LATIN: [(&str, &str, &str); 9] = [
    (
        "en",
        "the and of to is that it you was for with this are have not they what we i my be your he \
         she but do don't it's i'm so on in at as can from there will would about just",
        "",
    ),
    (
        "de",
        "der die und das ist nicht ich ein eine zu den mit auf wir sie es von auch aber dem war \
         haben für sich du mir wie noch nur im bei oder wenn dass hat",
        "äöüß",
    ),
    (
        "nl",
        "de het een en van ik niet dat is op te zijn maar ook voor met die er wat we hij je naar \
         aan heb dan nog bij om deze wel geen",
        "",
    ),
    (
        "fr",
        "le la les et est pas que je un une des vous nous du dans pour il elle ce mais qui sur \
         avec on c'est j'ai ça sont plus tout très bien au aux",
        "œêèùûîô",
    ),
    (
        "es",
        "el la los las que de y es no en un una por con para lo se pero está muy yo como más del \
         al esto eso hay porque cuando mi",
        "ñ¿¡",
    ),
    (
        "pt",
        "o a os as que de e é não em um uma por com para do da no na se mas eu muito você está \
         mais isso ao dos das quando meu",
        "ãõ",
    ),
    (
        "it",
        "il la che di e è non un una per con sono ma si lo gli della del come ho questo anche più \
         io in c'è mi perché molto quando nel",
        "ìò",
    ),
    (
        "pl",
        "i w nie na się to że jest z do jak co ale tak po jestem był dla ja o od przez tylko może \
         już bardzo jej mnie czy są",
        "ąćęłńśźż",
    ),
    (
        "vi",
        "",
        "ăđơưạảấầẩẫậắằẳẵặẹẻẽếềểễệỉịọỏốồổỗộớờởỡợụủứừửữựỳỵỷỹ",
    ),
];

/// The language of `words`, or `None` when they do not tell: too few, or too
/// like two languages at once.
pub(super) fn language<'a>(words: impl Iterator<Item = &'a str> + Clone) -> Option<&'static str> {
    let mut scripts = [
        ("ar", 0usize),
        ("el", 0),
        ("ko", 0),
        ("ru", 0),
        ("ja", 0),
        ("zh", 0),
        ("", 0),
    ];
    for c in words.clone().flat_map(str::chars) {
        let script = match c {
            '\u{600}'..='\u{6ff}' | '\u{750}'..='\u{77f}' => 0,
            '\u{370}'..='\u{3ff}' | '\u{1f00}'..='\u{1fff}' => 1,
            '\u{1100}'..='\u{11ff}' | '\u{ac00}'..='\u{d7af}' => 2,
            '\u{400}'..='\u{4ff}' => 3,
            '\u{3040}'..='\u{30ff}' => 4,
            '\u{3400}'..='\u{9fff}' | '\u{20000}'..='\u{3134f}' => 5,
            c if c.is_alphabetic() => 6,
            _ => continue,
        };
        scripts[script].1 += 1;
    }
    let kana = scripts[4].1;
    if kana * 10 > scripts[5].1 {
        scripts[4].1 += std::mem::take(&mut scripts[5].1);
    }
    let (found, _) = *scripts.iter().filter(|s| s.1 > 0).max_by_key(|s| s.1)?;
    if !found.is_empty() {
        return Some(found);
    }
    let mut scores = [0.0f32; LATIN.len()];
    for word in words {
        let word = word.to_lowercase().replace('\u{2019}', "'");
        let bare = word.trim_matches(|c: char| !c.is_alphanumeric());
        let knows = |list: &str| list.split_whitespace().any(|w| w == bare);
        let shared = LATIN.iter().filter(|(_, list, _)| knows(list)).count();
        for ((_, list, letters), score) in LATIN.iter().zip(&mut scores) {
            if knows(list) {
                *score += 1.0 / shared as f32;
            }
            if word.contains(|c| letters.contains(c)) {
                *score += 1.0;
            }
        }
    }
    let mut order: Vec<usize> = (0..LATIN.len()).collect();
    order.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));
    let (first, second) = (scores[order[0]], scores[order[1]]);
    (first >= 2.0 && first >= second * 1.3).then_some(LATIN[order[0]].0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_sentence_tells_its_language() {
        for (code, said) in [
            (
                "en",
                "So what we want to do is show you how this works, and why it matters.",
            ),
            (
                "de",
                "Ich habe das nicht gesehen, aber wir sind auch noch nicht fertig.",
            ),
            (
                "nl",
                "Ik heb het niet gezien, maar we zijn er ook nog niet mee klaar.",
            ),
            (
                "fr",
                "Je ne sais pas, mais c'est très bien et nous sommes dans la maison.",
            ),
            (
                "es",
                "No lo sé, pero está muy bien y los niños están en la casa.",
            ),
            (
                "pt",
                "Eu não sei, mas isso é muito bom e você está em casa com a mãe.",
            ),
            (
                "it",
                "Non lo so, ma questo è molto bello e sono anche io in casa.",
            ),
            (
                "pl",
                "Nie wiem, ale to jest bardzo dobre i tak się już stało.",
            ),
            ("vi", "Tôi không biết nhưng điều này rất tốt cho chúng ta."),
            ("ru", "Я не знаю, но это очень хорошо."),
            ("el", "Δεν ξέρω, αλλά αυτό είναι πολύ καλό."),
            ("ar", "لا أعرف ولكن هذا جيد جدا"),
            ("ko", "잘 모르겠지만 정말 좋네요."),
            ("ja", "私は知りませんが、これは本当に良いです。"),
            ("zh", "我不知道，但是这个很好。"),
        ] {
            assert_eq!(
                super::language(said.split_whitespace()),
                Some(code),
                "{said}"
            );
        }
        for said in ["", "12 34", "Okay.", "Lumit Studio"] {
            assert_eq!(super::language(said.split_whitespace()), None, "{said}");
        }
    }
}
