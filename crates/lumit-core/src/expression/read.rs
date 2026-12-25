use super::script::{self, Language};

#[must_use]
pub fn fault(language: Language, expression: &str) -> Option<String> {
    match language {
        Language::JavaScript => match script::compile(expression) {
            Err(why) => Some(why),
            Ok(program) if !script::names_known(&program) => {
                Some("it reads a name Lumit does not know".into())
            }
            Ok(_) => None,
        },
        Language::Rhai => super::with_engine(|engine| engine.compile_expression(expression).err())
            .map(|why| why.to_string()),
    }
}
