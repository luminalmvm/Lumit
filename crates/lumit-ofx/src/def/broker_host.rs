use super::*;

impl PluginHost for BrokerHost {
    fn render(
        &self,
        instance: Uuid,
        time: f64,
        params: &ParamSnapshot,
        source: Frame16,
        neighbours: &[(i32, Frame16)],
    ) -> Rendering {
        self.render_inputs(instance, time, params, source, neighbours, None)
    }

    fn render_shared(
        &self,
        id: Uuid,
        time: f64,
        params: &ParamSnapshot,
        planes: &lumit_core::fx::registry::working::Shared,
    ) -> Result<Option<usize>, String> {
        self.call(Access::Frame, id, params, |broker, instance| {
            broker.render_shared(instance, time, params, planes)
        })
    }

    fn render_inputs(
        &self,
        instance: Uuid,
        time: f64,
        params: &ParamSnapshot,
        source: Frame16,
        neighbours: &[(i32, Frame16)],
        target: Option<Frame16>,
    ) -> Rendering {
        let answer = self.call(Access::Frame, instance, params, |broker, id| {
            let mut request = RenderRequest::filter(time, source.clone());
            request.neighbours = neighbours.to_vec();
            if let Some(to) = target {
                request
                    .inputs
                    .insert(crate::render::SOURCE_TO_CLIP.to_owned(), to);
            }
            broker
                .render_frame(id, &request, &|_, _| None, Some(params))
                .map_err(|error| error.to_string())
        });
        match answer {
            Ok(answer) => Rendering {
                frame: answer.frame,
                error: answer.error,
            },
            Err(error) => Rendering {
                frame: source,
                error: Some(error),
            },
        }
    }

    fn frames_needed(&self, instance: Uuid, time: f64, params: &ParamSnapshot) -> Option<Vec<i32>> {
        self.call(Access::Frame, instance, params, |broker, id| {
            if broker.is_disabled() {
                return Ok(None);
            }
            broker
                .set_params(id, params.clone())
                .map_err(|e| e.to_string())?;
            Ok(broker.frames_needed(id, time))
        })
        .ok()
        .flatten()
    }

    fn press(
        &self,
        instance: Uuid,
        time: f64,
        params: &ParamSnapshot,
        name: &str,
        source: Frame16,
    ) -> Result<Settled, String> {
        self.call(Access::Press, instance, params, |broker, id| {
            broker
                .set_params(id, params.clone())
                .map_err(|e| e.to_string())?;
            broker
                .press(id, name, time, &source)
                .map_err(|e| e.to_string())
        })
    }

    fn settle(
        &self,
        instance: Uuid,
        made_with: &ParamSnapshot,
        handed: &ParamSnapshot,
    ) -> Result<Settled, String> {
        self.call(Access::Frame, instance, made_with, |broker, id| {
            broker
                .set_params(id, handed.clone())
                .map_err(|e| e.to_string())?;
            broker.settle(id, 0.0).map_err(|e| e.to_string())
        })
    }
}
