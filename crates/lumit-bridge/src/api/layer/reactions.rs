use super::*;
use lumit_core::ops::Op;
use lumit_core::reactions::{self, Ask, Hearing, Reaction};

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BridgeHearing {
    Comp,
    Layer(uuid::Uuid),
    Band(uuid::Uuid),
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeBand {
    pub id: uuid::Uuid,
    pub from: f64,
    pub to: f64,
    pub floor: f64,
    pub ceiling: f64,
    pub threshold: f64,
}

const BAND_ROWS: [&str; 5] = ["from", "to", "floor", "ceiling", "threshold"];

fn is_band(e: &EffectInstance) -> bool {
    e.effect.match_name == lumit_core::fx::drivers::frequency_band::MATCH_NAME
}

impl LayerReference {
    #[frb(sync)]
    pub fn react(
        &self,
        effect: Option<uuid::Uuid>,
        params: Vec<String>,
        reaction: String,
        hearing: BridgeHearing,
        frame: i64,
    ) -> Result<(), BridgeError> {
        let layer = self.graph_subject()?;
        let comp = self.composition()?;
        let time = comp
            .frame_rate
            .time_of_frame(frame)
            .map_err(|_| BridgeError::InvalidTime)?;
        let ask = Ask {
            reaction: Reaction::from_id(&reaction).ok_or(BridgeError::UnknownEffectName)?,
            hearing: match hearing {
                BridgeHearing::Comp => Hearing::Comp,
                BridgeHearing::Layer(id) => Hearing::Layer(id),
                BridgeHearing::Band(id) => Hearing::Band(id),
            },
            amount: None,
            at: lumit_core::time::layer_time(time.0.to_f64(), layer.start_offset.0),
        };
        let rows: Vec<&str> = params.iter().map(String::as_str).collect();
        let Some(id) = effect else {
            let (effects, graph) = reactions::react_transform(&comp, &layer, &rows, ask)
                .map_err(|_| BridgeError::InvalidItem)?;
            if self.graph_clip.is_some() {
                return self.commit_graph(graph, Some(effects));
            }
            let (comp, layer) = (self.comp_id, self.layer_id);
            let ops = vec![
                Op::SetLayerEffects {
                    comp,
                    layer,
                    effects,
                },
                Op::SetLayerGraph {
                    comp,
                    layer,
                    graph: Box::new(graph),
                },
            ];
            return self.commit(Op::Batch { ops });
        };
        let target = layer
            .effects
            .iter()
            .find(|e| e.id == id)
            .ok_or(BridgeError::InvalidItem)?;
        let graph = reactions::react(&comp, &layer.graph, target, &rows, ask)
            .map_err(|_| BridgeError::InvalidItem)?;
        self.commit_graph(graph, None)
    }

    #[frb(sync)]
    pub fn frequency_bands(&self, frame: i64) -> Result<Vec<BridgeBand>, BridgeError> {
        let layer = self.graph_subject()?;
        let time = self
            .composition()?
            .frame_rate
            .time_of_frame(frame)
            .map_err(|_| BridgeError::InvalidTime)?;
        let lt = lumit_core::time::layer_time(time.0.to_f64(), layer.start_offset.0);
        let bands = layer.graph.nodes.iter().filter(|n| is_band(n));
        Ok(bands
            .map(|n| {
                let [from, to, floor, ceiling, threshold] =
                    BAND_ROWS.map(|row| n.float_at(row, lt).unwrap_or(0.0));
                BridgeBand {
                    id: n.id,
                    from,
                    to,
                    floor,
                    ceiling,
                    threshold,
                }
            })
            .collect())
    }

    #[frb(sync)]
    pub fn paste_band(&self, band: BridgeBand, onto: Vec<uuid::Uuid>) -> Result<(), BridgeError> {
        let mut graph = self.graph_subject()?.graph;
        let values = [band.from, band.to, band.floor, band.ceiling, band.threshold];
        let picked = graph
            .nodes
            .iter_mut()
            .filter(|n| is_band(n) && onto.contains(&n.id));
        for node in picked {
            for (row, value) in BAND_ROWS.iter().zip(values) {
                for p in node.params.iter_mut().filter(|p| p.id == *row) {
                    p.value = lumit_core::model::EffectValue::Float(
                        lumit_core::anim::Property::fixed(value),
                    );
                }
            }
        }
        self.commit_graph(graph, None)
    }
}
