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
        let Some(mut broker) = self.broker.lock() else {
            return Err(BUSY.to_owned());
        };
        let instance = self
            .instance_of(&mut broker, id, params)
            .ok_or("the plugin would not make an instance")?;
        let result = broker.render_shared(instance, time, params, planes);
        let notes = broker.take_notes();
        drop(broker);
        file(notes);
        result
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
        let Some(mut broker) = self.broker.lock() else {
            return Rendering {
                frame: source,
                error: Some(BUSY.to_owned()),
            };
        };
        let Some(id) = self.instance_of(&mut broker, instance, params) else {
            return Rendering {
                frame: source,
                error: Some("the plugin would not make an instance".to_owned()),
            };
        };
        let mut request = RenderRequest::filter(time, source.clone());
        // The layer's decoded neighbours go across with the frame. A plugin
        // that asks for a frame beyond them gets the frame in hand, which is
        // what the spec says an unfetchable clip gives.
        request.neighbours = neighbours.to_vec();
        if let Some(to) = target {
            request
                .inputs
                .insert(crate::render::SOURCE_TO_CLIP.to_owned(), to);
        }
        let answer = broker.render_frame(id, &request, &|_, _| None, Some(params));
        let notes = broker.take_notes();
        drop(broker);
        file(notes);
        match answer {
            Ok(answer) => Rendering {
                frame: answer.frame,
                error: answer.error,
            },
            Err(error) => Rendering {
                frame: source,
                error: Some(error.to_string()),
            },
        }
    }

    fn frames_needed(&self, instance: Uuid, time: f64, params: &ParamSnapshot) -> Option<Vec<i32>> {
        let mut broker = self.broker.lock()?;
        if broker.is_disabled() {
            return None;
        }
        let id = self.instance_of(&mut broker, instance, params)?;
        broker.set_params(id, params.clone()).ok()?;
        broker.frames_needed(id, time)
    }

    fn press(
        &self,
        instance: Uuid,
        time: f64,
        params: &ParamSnapshot,
        name: &str,
        source: Frame16,
    ) -> Result<Settled, String> {
        // A render in flight finishes first, then the flag goes up so no other
        // render queues behind the plugin's window.
        let mut broker = self.broker.broker.lock();
        let id = self
            .instance_of(&mut broker, instance, params)
            .ok_or_else(|| "the plugin would not make an instance".to_owned())?;
        broker
            .set_params(id, params.clone())
            .map_err(|error| error.to_string())?;
        self.broker.pressing.store(true, Ordering::Release);
        let answer = broker.press(id, name, time, &source);
        self.broker.pressing.store(false, Ordering::Release);
        let notes = broker.take_notes();
        drop(broker);
        file(notes);
        answer.map_err(|error| error.to_string())
    }

    fn settle(
        &self,
        instance: Uuid,
        made_with: &ParamSnapshot,
        handed: &ParamSnapshot,
    ) -> Result<Settled, String> {
        let mut broker = self.broker.lock().ok_or_else(|| BUSY.to_owned())?;
        let id = self
            .instance_of(&mut broker, instance, made_with)
            .ok_or_else(|| "the plugin would not make an instance".to_owned())?;
        broker
            .set_params(id, handed.clone())
            .map_err(|error| error.to_string())?;
        let answer = broker.settle(id, 0.0);
        let notes = broker.take_notes();
        drop(broker);
        file(notes);
        answer.map_err(|error| error.to_string())
    }
}
