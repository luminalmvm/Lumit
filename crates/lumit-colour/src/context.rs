use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::error::{ColourError, Result};
use lumit_core::connections::{allowed, computer, permits};
use lumit_ingress::files::network_server;

const PASSES: usize = 16;
const LONGEST: usize = 4096;
const MOST_FOLDERS: usize = 100;
const MOST_VARIABLES: usize = 1000;
const FOLDER_WORK: u64 = 16;

#[derive(Debug, Clone, Default)]
pub struct Context {
    declared: bool,
    vars: BTreeMap<String, Var>,
    own_servers: Vec<String>,
}

#[derive(Debug, Clone)]
struct Var {
    value: String,
    own: bool,
}

impl Context {
    pub(crate) fn from_config(declared: Option<Vec<(String, String)>>) -> Self {
        let stated = |(name, value)| (name, Var { value, own: false });
        Self {
            declared: declared.is_some(),
            vars: declared
                .into_iter()
                .flatten()
                .take(MOST_VARIABLES)
                .map(stated)
                .collect(),
            own_servers: Vec::new(),
        }
    }

    pub(crate) fn read_process_environment(&mut self, dir: &Path) {
        let all: BTreeMap<_, _> = std::env::vars_os()
            .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
            .collect();
        self.own_values(all.values());
        self.overlay(|name| std::env::var(name).ok(), || all);
        self.own_folder(dir);
        if let Ok(real) = dir.canonicalize() {
            self.own_folder(&real);
        }
    }

    fn own_values<'a>(&mut self, values: impl Iterator<Item = &'a String>) {
        let parts = values.flat_map(|value| value.split(';'));
        let named = parts.filter_map(|part| network_server(part.trim_matches([' ', '"'])));
        self.own_servers.extend(named);
    }

    fn own_folder(&mut self, dir: &Path) {
        let Some(server) = network_server(&dir.to_string_lossy()) else {
            return;
        };
        let short = server.split('.').next().unwrap_or_default();
        if short.contains(|c: char| !c.is_ascii_digit()) {
            self.own_servers.push(short.to_owned());
        }
        self.own_servers.push(server);
    }

    fn overlay(
        &mut self,
        lookup: impl Fn(&str) -> Option<String>,
        all: impl FnOnce() -> BTreeMap<String, String>,
    ) {
        let set: Vec<_> = if self.declared {
            let set = |name: &String| Some((name.clone(), lookup(name)?));
            self.vars.keys().filter_map(set).collect()
        } else {
            all().into_iter().collect()
        };
        for (name, value) in set {
            let first = value.split(['/', '\\']).next().unwrap_or_default();
            let named = (!first.contains(':')).then(|| first.to_lowercase());
            self.own_servers.extend(network_server(&value).or(named));
            self.vars.insert(name, Var { value, own: true });
        }
    }

    fn expand(&self, text: &str) -> Result<(String, bool)> {
        let mut out = text.to_string();
        let mut own = false;
        let unresolved = || ColourError::ContextVariable {
            path: text.to_string(),
        };
        if !out.contains(['$', '%']) {
            return Ok((out, own));
        }
        let usable = |(name, var): &(&String, &Var)| !name.is_empty() && var.value.len() <= LONGEST;
        let mut vars: Vec<(&String, &Var)> = self.vars.iter().filter(usable).collect();
        vars.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.0.cmp(b.0)));
        for _ in 0..=PASSES {
            let before = out.clone();
            for (name, var) in &vars {
                let filled = out
                    .replace(&format!("${{{name}}}"), &var.value)
                    .replace(&format!("${name}"), &var.value)
                    .replace(&format!("%{name}%"), &var.value);
                own |= var.own && filled != out;
                out = filled;
                if out.len() > LONGEST {
                    return Err(unresolved());
                }
            }
            if !out.contains(['$', '%']) {
                return Ok((out, own));
            }
            if out == before {
                break;
            }
        }
        Err(unresolved())
    }

    fn may_reach(&self, path: &Path) -> bool {
        network_server(&path.to_string_lossy())
            .is_none_or(|server| self.own_servers.contains(&server))
    }
}

impl Config {
    pub fn resolve_lut_path(&self, src: &str) -> Result<PathBuf> {
        let (name, own) = self.context.expand(src)?;
        self.places(&name, own)
            .into_iter()
            .find(|place| place.is_file())
            .ok_or(ColourError::LutFileNotFound { name })
    }

    pub(crate) fn search_work(&self) -> u64 {
        let folders = self.search_paths.len().min(MOST_FOLDERS) as u64;
        folders * (FOLDER_WORK + self.context.vars.len() as u64)
    }

    fn places(&self, name: &str, own: bool) -> Vec<PathBuf> {
        self.every_place(name, own)
            .filter(|(place, known)| *known && permits(place))
            .map(|(place, _)| place)
            .collect()
    }

    pub(crate) fn waiting(&self, src: &str) -> Vec<String> {
        let Ok((name, own)) = self.context.expand(src) else {
            return Vec::new();
        };
        let mut asked = BTreeSet::new();
        self.every_place(&name, own)
            .filter(|(place, _)| !permits(place))
            .filter_map(|(place, _)| place.into_os_string().into_string().ok())
            .filter(|place| computer(place).is_some_and(|c| asked.insert(c.name)))
            .collect()
    }

    fn every_place<'a>(
        &'a self,
        name: &'a str,
        own: bool,
    ) -> impl Iterator<Item = (PathBuf, bool)> + 'a {
        let whole = Path::new(name).is_absolute();
        let folders = self.search_paths.iter().take(MOST_FOLDERS);
        folders.filter_map(move |from| {
            let (folder, folders_own) = self.context.expand(from).ok()?;
            let known = (whole || allowed(&folder)) && allowed(name);
            let place = self.dir.join(folder).join(name);
            let own = own || (folders_own && !whole);
            let reached = !(cfg!(windows) && own) || self.context.may_reach(&place);
            reached.then_some((place, known))
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn the_process_environment_overrides_the_config_and_fills_the_path() {
        let mut context = Context::from_config(Some(vec![
            ("SHOT".into(), "sh010".into()),
            ("SHOTNAME".into(), "plate".into()),
            ("SEQ".into(), "sq01".into()),
        ]));
        context.overlay(
            |name| (name == "SHOT").then(|| "sh020".to_string()),
            BTreeMap::new,
        );
        let filled = context.expand("${SEQ}/$SHOTNAME_$SHOT/%SEQ%.cube");
        assert_eq!(filled.unwrap().0, "sq01/plate_sh020/sq01.cube");
        assert!(matches!(
            context.expand("$TAKE/grade.cube"),
            Err(ColourError::ContextVariable { .. })
        ));
    }

    #[cfg(windows)]
    #[test]
    fn a_path_a_variable_fills_is_looked_for_on_the_servers_this_machine_uses() {
        use lumit_core::connections::set_known;

        let places = |folder: &str, src: &str| {
            let text = format!(
                "ocio_profile_version: 2\nsearch_path: ['{folder}']\nenvironment: \
                 {{SHOT: sh010, GRADE_sh010: '1', GRADE_sh020: '1', ROOT: x, NAS: x, SHOWS: x, FARM: '//nas3/luts'}}\n"
            );
            let mut config = Config::parse(Path::new(r"C:\show"), &text).unwrap();
            config.context.overlay(
                |name| match name {
                    "SHOT" => Some("sh020".into()),
                    "ROOT" => Some(r"\\Nas\luts".into()),
                    "NAS" => Some("nas2".into()),
                    "SHOWS" => Some("nas6/shows".into()),
                    _ => None,
                },
                BTreeMap::new,
            );
            config.context.own_values(
                [
                    r#"C:\tools; "\\nas7\show""#.to_string(),
                    r"\\nas8\show".into(),
                ]
                .iter(),
            );
            for dir in [r"\\Nas4.studio.local\ocio", r"\\?\UNC\10.0.0.5\ocio"] {
                config.context.own_folder(Path::new(dir));
            }
            let (name, own) = config.context.expand(src).unwrap();
            config.places(&name, own).len()
        };
        for src in [
            r"$ROOT\a.cube",
            "//nas/shows/$SHOT.cube",
            "$FARM/a.cube",
            "//elsewhere/luts/a.cube",
        ] {
            assert_eq!(places("luts", src), 0, "{src} before it is allowed");
        }
        let known = [
            "elsewhere",
            "sh020.elsewhere",
            "nas4.elsewhere",
            "10",
            "10.0.0.5",
            "nas",
            "nas2",
            "nas3",
            "nas4",
            "nas4.studio.local",
            "nas6",
            "nas7",
            "nas8",
        ];
        set_known(known.map(String::from).into());
        for src in [
            r"\\elsewhere\$SHOT\a.cube",
            "//elsewhere/luts/%SHOT%.cube",
            "//elsewhere/luts/${GRADE_$SHOT}.cube",
            r"\\?\UNC\elsewhere\luts\${SHOT}.cube",
            r"\\${SHOT}.elsewhere\luts\a.cube",
            "//nas4.elsewhere/luts/$SHOT.cube",
            "//10/luts/$SHOT.cube",
            r"\\.\C:\..\UNC\elsewhere\luts\$SHOT.cube",
            "//?/C:/../UNC/elsewhere/luts/$SHOT.cube",
            r"\\.\UNC\nas\luts\..\..\elsewhere\luts\$SHOT.cube",
        ] {
            assert_eq!(places("luts", src), 0, "{src}");
        }
        assert_eq!(places("//elsewhere/$SHOT", "a.cube"), 0);
        assert_eq!(places("$SHOT/luts", "//elsewhere/luts/a.cube"), 1);
        for src in [
            r"$ROOT\a.cube",
            "//nas/shows/$SHOT.cube",
            "//$NAS/luts/a.cube",
            "//$SHOWS/a.cube",
            "//nas4.studio.local/shows/$SHOT.cube",
            "//nas4/shows/$SHOT.cube",
            "//10.0.0.5/shows/$SHOT.cube",
            r"\\?\Volume{09a54e07-37f8-4c63-a704-45fb1333b3b5}\luts\$SHOT.cube",
            r"C:\luts\$SHOT.cube",
            "$FARM/a.cube",
            "//nas7/luts/$SHOT.cube",
            "//nas8/luts/$SHOT.cube",
            "//nas3/luts/a.cube",
        ] {
            assert_eq!(places("luts", src), 1, "{src}");
        }
        set_known(Default::default());
    }

    #[cfg(windows)]
    #[test]
    fn a_table_waits_for_its_computer_unless_a_variable_led_there() {
        let text = "ocio_profile_version: 2\nsearch_path: ['luts', '//shared.invalid/show']\n\
                    environment: {SHOT: a}\n";
        let mut config = Config::parse(Path::new(r"C:\show"), text).unwrap();
        let set = |name: &str| (name == "SHOT").then(|| "sh020".to_string());
        config.context.overlay(set, BTreeMap::new);
        let waiting = |src: &str| -> Vec<_> {
            let files = config.waiting(src);
            files.iter().map(|f| computer(f).unwrap().name).collect()
        };
        assert_eq!(waiting("film.cube"), ["shared.invalid"]);
        assert_eq!(
            waiting(r"\\tables.invalid\luts\film.cube"),
            ["tables.invalid"]
        );
        assert!(waiting(r"C:\luts\film.cube").is_empty());
        assert!(waiting("//tables.invalid/luts/$SHOT.cube").is_empty());
        assert!(waiting(r"\\.\C:\..\UNC\tables.invalid\luts\film.cube").is_empty());
        assert_eq!(config.places(r"C:\luts\film.cube", false).len(), 2);
        assert_eq!(config.places("film.cube", false).len(), 1);
    }
}
