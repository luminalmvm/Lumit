use super::*;

struct TwoInputs;

impl PluginHost for TwoInputs {
    fn render(
        &self,
        _: Uuid,
        _: f64,
        _: &ParamSnapshot,
        source: Frame16,
        _: &[(i32, Frame16)],
    ) -> Rendering {
        Rendering {
            frame: source,
            error: None,
        }
    }

    fn render_shared(
        &self,
        _: Uuid,
        time: f64,
        _: &ParamSnapshot,
        planes: &lumit_core::fx::registry::working::Shared,
    ) -> Result<Option<usize>, String> {
        Ok((time > 0.0).then_some(planes.offsets.len() + 1))
    }

    fn render_inputs(
        &self,
        _: Uuid,
        _: f64,
        _: &ParamSnapshot,
        source: Frame16,
        _: &[(i32, Frame16)],
        target: Option<Frame16>,
    ) -> Rendering {
        Rendering {
            frame: target.unwrap_or(source),
            error: None,
        }
    }

    fn frames_needed(&self, _: Uuid, _: f64, _: &ParamSnapshot) -> Option<Vec<i32>> {
        None
    }

    fn press(
        &self,
        _: Uuid,
        _: f64,
        _: &ParamSnapshot,
        _: &str,
        _: Frame16,
    ) -> Result<Settled, String> {
        Err("not this test".to_owned())
    }
}

struct OneInput;

impl PluginHost for OneInput {
    fn render(
        &self,
        _: Uuid,
        _: f64,
        _: &ParamSnapshot,
        source: Frame16,
        _: &[(i32, Frame16)],
    ) -> Rendering {
        Rendering {
            frame: source,
            error: None,
        }
    }

    fn frames_needed(&self, _: Uuid, _: f64, _: &ParamSnapshot) -> Option<Vec<i32>> {
        None
    }

    fn press(
        &self,
        _: Uuid,
        _: f64,
        _: &ParamSnapshot,
        _: &str,
        _: Frame16,
    ) -> Result<Settled, String> {
        Err("not this test".to_owned())
    }
}

fn picture(value: f32) -> Frame16 {
    Frame16::from_f32(1, 1, &[value; 4]).unwrap()
}

fn between(host: &dyn PluginHost, target: Option<Frame16>) -> Rendering {
    let params = ParamSnapshot::new();
    host.render_inputs(Uuid::nil(), 0.0, &params, picture(0.25), &[], target)
}

fn scanned(identifier: &str) -> Gated {
    Gated {
        identifier: identifier.to_owned(),
        inner: Arc::new(TwoInputs),
    }
}

#[test]
fn a_scanned_transition_is_handed_the_incoming_clip() {
    let host = scanned("test.forwarding.on");
    let drawn = between(&host, Some(picture(1.0)));
    assert_eq!(drawn.error, None);
    assert_eq!(drawn.frame, picture(1.0));
    assert_eq!(between(&host, None).frame, picture(0.25));
}

#[test]
fn a_transition_switched_off_shows_the_outgoing_clip_and_says_so() {
    let identifier = "test.forwarding.off";
    let host = scanned(identifier);
    set_enabled(identifier, false);
    let drawn = between(&host, Some(picture(1.0)));
    set_enabled(identifier, true);
    assert_eq!(drawn.error.as_deref(), Some(DISABLED_REASON));
    assert_eq!(drawn.frame, picture(0.25));
}

#[test]
fn a_host_that_takes_one_picture_never_drops_the_second_quietly() {
    let drawn = between(&OneInput, Some(picture(1.0)));
    assert!(drawn.error.is_some());
    assert_eq!(drawn.frame, picture(0.25));
    assert_eq!(between(&OneInput, None).error, None);
    let why = between(&Absent, None).error;
    assert!(why.is_some());
    assert_eq!(between(&Absent, Some(picture(1.0))).error, why);
}

#[test]
fn scanned_plugins_forward_shared_frames_and_retry_after_a_miss() {
    let identifier = "test.forwarding.shared";
    let host = scanned(identifier);
    let planes = lumit_core::fx::registry::working::Shared {
        handle: Arc::new(tempfile::tempfile().unwrap().into()),
        allocation: 768,
        stride: 256,
        size: (1, 1),
        uuid: [0; 16],
        offsets: vec![-1],
    };
    let draw = |time| host.render_shared(Uuid::nil(), time, &ParamSnapshot::new(), &planes);
    assert_eq!(draw(0.0), Ok(None));
    assert_eq!(draw(1.0), Ok(Some(2)));
    set_enabled(identifier, false);
    assert_eq!(draw(2.0), Err(DISABLED_REASON.to_owned()));
    set_enabled(identifier, true);
    assert_eq!(draw(3.0), Ok(Some(2)));
}
