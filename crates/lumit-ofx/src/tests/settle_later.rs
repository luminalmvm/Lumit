use super::*;

use std::time::{Duration, Instant};

use crate::def::settling::{in_background, Landing, Late};

#[test]
fn a_plugin_that_hangs_on_an_edit_answers_it_later() {
    struct Hanging(parking_lot::Mutex<std::sync::mpsc::Receiver<()>>);

    impl PluginHost for Hanging {
        fn render(
            &self,
            _instance: uuid::Uuid,
            _time: f64,
            _params: &ParamSnapshot,
            source: Frame16,
            _neighbours: &[(i32, Frame16)],
        ) -> Rendering {
            Rendering {
                frame: source,
                error: None,
            }
        }

        fn frames_needed(
            &self,
            _instance: uuid::Uuid,
            _time: f64,
            _params: &ParamSnapshot,
        ) -> Option<Vec<i32>> {
            None
        }

        fn press(
            &self,
            _instance: uuid::Uuid,
            _time: f64,
            _params: &ParamSnapshot,
            _name: &str,
            _source: Frame16,
        ) -> Result<crate::instance::Settled, String> {
            Err("not this test".to_owned())
        }

        fn settle(
            &self,
            _instance: uuid::Uuid,
            _made_with: &ParamSnapshot,
            handed: &ParamSnapshot,
        ) -> Result<crate::instance::Settled, String> {
            self.0.lock().recv().map_err(|_| "let go".to_owned())?;
            let mut params = handed.clone();
            params.set("gain", PropValue::double(0.25));
            Ok(crate::instance::Settled {
                params,
                controls: crate::instance::Controls::default(),
            })
        }
    }

    static LANDED: parking_lot::Mutex<Vec<(uuid::Uuid, Vec<&'static str>)>> =
        parking_lot::Mutex::new(Vec::new());
    fn land(late: &Late) -> Landing {
        let rows = late.answer.rows.iter().map(|(row, _)| *row).collect();
        LANDED.lock().push((late.instance, rows));
        Landing::Kept
    }

    let mut props = PropertySet::new();
    props.seed(crate::ffi::prop_keys::PARAM_DEFAULT, PropValue::double(1.0));
    let descriptor = PluginDescriptor {
        identifier: "test.hanging".to_owned(),
        version: (1, 0),
        grouping: String::new(),
        label: "Hanging test plugin".to_owned(),
        contexts: vec![Context::Filter],
        params: vec![crate::describe::ParamDescription {
            name: "gain".to_owned(),
            param_type: crate::ffi::param_types::DOUBLE.to_owned(),
            props,
        }],
        clips: Vec::new(),
        temporal: false,
        render_thread_safety: None,
    };
    let schema: &'static EffectSchema = Box::leak(Box::new(
        crate::schema::schema_of(&descriptor).expect("a schema"),
    ));
    let (release, hold) = std::sync::mpsc::channel();
    let host = std::sync::Arc::new(Hanging(parking_lot::Mutex::new(hold)));
    let def = OfxEffectDef::new(&descriptor, schema, host);
    let mut inst = lumit_core::model::EffectInstance {
        id: uuid::Uuid::now_v7(),
        effect: lumit_core::model::EffectKey {
            namespace: lumit_core::model::EffectNamespace::Ofx,
            match_name: schema.match_name.to_owned(),
            version: 1,
            extra: serde_json::Map::new(),
        },
        enabled: true,
        params: Vec::new(),
        sample_temporally: false,
        custom_name: None,
        linked_pairs: Vec::new(),
        plugin_state: None,
        roto: None,
        extra: serde_json::Map::new(),
    };

    let asked = Instant::now();
    let answer = in_background(land, || def.settle(None, &inst));
    assert!(answer.is_none(), "the edit carries on without the answer");
    assert!(
        asked.elapsed() < Duration::from_secs(5),
        "the edit was held for {:?}",
        asked.elapsed()
    );

    let asked = Instant::now();
    for _ in 0..30 {
        inst.id = uuid::Uuid::now_v7();
        assert!(in_background(land, || def.settle(None, &inst)).is_none());
    }
    assert!(
        asked.elapsed() < Duration::from_secs(2),
        "thirty more layers were held for {:?}",
        asked.elapsed()
    );

    for _ in 0..31 {
        release.send(()).expect("the plugin lets go");
    }
    let until = Instant::now() + Duration::from_secs(30);
    let rows = loop {
        let landed = LANDED.lock().iter().find(|(id, _)| *id == inst.id).cloned();
        if let Some((_, rows)) = landed {
            break rows;
        }
        assert!(Instant::now() < until, "the answer never landed");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(rows, ["gain"], "the row the plugin wrote lands with it");
}
