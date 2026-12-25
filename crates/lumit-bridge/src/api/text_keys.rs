//! Keyed words on a text layer: the words its keys point at, and the edits the
//! Text row's stopwatch and box make. The engine works out the word at a time
//! and where a key goes, so the row only shows and forwards.

use flutter_rust_bridge::frb;
use lumit_core::model::{LayerKind, TextDocument};
use lumit_core::text::keys::TextKeys;
use lumit_core::text::number::{NumberFormat, TextNumber};
use lumit_core::time::{FrameRate, Rational};

use crate::api::{effect::BridgeScalar, layer::LayerReference, BridgeError};

/// The words a text layer's keys point at, and the keys. Each key's value is
/// a whole index into `words`. A held key switches the words at the next key,
/// a linear or eased one fades into them.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeTextKeys {
    pub words: Vec<String>,
    /// On the composition's clock, like every other channel.
    pub index: BridgeScalar,
}

#[frb(ignore)]
pub(crate) fn read(keys: Option<&TextKeys>, offset: Rational) -> Option<BridgeTextKeys> {
    keys.map(|keys| BridgeTextKeys {
        words: keys.words.clone(),
        index: BridgeScalar::read_at(&keys.index, offset),
    })
}

/// The keys as the model holds them. A key value is rounded to a whole index,
/// so a key added partway through a fade points at a word rather than between.
#[frb(ignore)]
pub(crate) fn write(
    keys: Option<BridgeTextKeys>,
    offset: Rational,
) -> Result<Option<Box<TextKeys>>, BridgeError> {
    let Some(keys) = keys else {
        return Ok(None);
    };
    let mut animation = keys.index.animation_at(offset)?;
    #[allow(clippy::cast_precision_loss)] // a short list of words
    let last = keys.words.len().saturating_sub(1) as f64;
    if let lumit_core::anim::Animation::Keyframed(list) = &mut animation {
        for key in list {
            key.value = key.value.round().clamp(0.0, last);
        }
    }
    Ok(Some(Box::new(TextKeys {
        words: keys.words,
        index: keys.index.property(animation, offset)?,
    })))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeNumberFormat {
    Number,
    Timecode,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeTextNumber {
    pub value: BridgeScalar,
    pub decimals: u8,
    pub prefix: String,
    pub suffix: String,
    pub separator: bool,
    pub format: BridgeNumberFormat,
    pub rate_num: u32,
    pub rate_den: u32,
}

#[frb(ignore)]
pub(crate) fn read_number(
    number: Option<&TextNumber>,
    offset: Rational,
) -> Option<BridgeTextNumber> {
    number.map(|n| BridgeTextNumber {
        value: BridgeScalar::read_at(&n.value, offset),
        decimals: n.decimals,
        prefix: n.prefix.clone(),
        suffix: n.suffix.clone(),
        separator: n.separator,
        format: match n.format {
            NumberFormat::Number => BridgeNumberFormat::Number,
            NumberFormat::Timecode => BridgeNumberFormat::Timecode,
        },
        rate_num: n.rate.map_or(0, FrameRate::num),
        rate_den: n.rate.map_or(0, FrameRate::den),
    })
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeTextSource {
    pub scalar: BridgeScalar,
    pub counts: bool,
    pub decimals: u8,
    pub text: String,
    pub driven: bool,
}

#[frb(ignore)]
pub(crate) fn source(document: &TextDocument, offset: Rational) -> BridgeTextSource {
    let scalar = match (&document.number, &document.keys) {
        (Some(n), _) => BridgeScalar::read_at(&n.value, offset),
        (None, Some(k)) => BridgeScalar::read_at(&k.index, offset),
        (None, None) => BridgeScalar::Static(0.0),
    };
    BridgeTextSource {
        scalar,
        counts: document.number.is_some(),
        decimals: document.number.as_ref().map_or(0, |n| n.decimals),
        text: document.text.clone(),
        driven: document
            .expression
            .as_deref()
            .is_some_and(|e| !e.trim().is_empty()),
    }
}

#[frb(ignore)]
pub(crate) fn write_number(
    number: Option<BridgeTextNumber>,
    offset: Rational,
) -> Result<Option<Box<TextNumber>>, BridgeError> {
    let Some(n) = number else {
        return Ok(None);
    };
    Ok(Some(Box::new(TextNumber {
        value: n.value.property_at(offset)?,
        decimals: n.decimals.min(10),
        prefix: n.prefix,
        suffix: n.suffix,
        separator: n.separator,
        format: match n.format {
            BridgeNumberFormat::Number => NumberFormat::Number,
            BridgeNumberFormat::Timecode => NumberFormat::Timecode,
        },
        rate: FrameRate::new(n.rate_num, n.rate_den).ok(),
    })))
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeShownText {
    pub words: String,
    pub dx: f64,
    pub dy: f64,
}

impl LayerReference {
    /// The text document and the layer time of comp frame `frame`.
    #[frb(ignore)]
    fn text_at_frame(&self, frame: i64) -> Result<(TextDocument, Rational), BridgeError> {
        let doc = self.document()?;
        let comp = doc.comp(self.comp_id).ok_or(BridgeError::InvalidComp)?;
        let layer = comp
            .layers
            .iter()
            .find(|l| l.id == self.layer_id)
            .ok_or(BridgeError::InvalidLayer)?;
        let LayerKind::Text { document } = &layer.kind else {
            return Err(BridgeError::NotText);
        };
        let lt = comp
            .frame_rate
            .time_of_frame(lumit_core::group::retime::shown_frame(
                comp,
                self.layer_id,
                frame,
            ))
            .ok()
            .and_then(|t| t.0.checked_sub(layer.start_offset.0).ok())
            .ok_or(BridgeError::InvalidTime)?;
        Ok((document.clone(), lt))
    }

    #[frb(ignore)]
    fn put_text_document(&self, document: TextDocument) -> Result<(), BridgeError> {
        self.commit(lumit_core::ops::Op::SetTextDocument {
            comp: self.comp_id,
            layer: self.layer_id,
            document,
            graph: None,
        })
    }

    /// The words typed, keyed or counted at comp frame `frame`. During a fade,
    /// the word with more of the weight.
    #[frb(sync)]
    pub fn text_at(&self, frame: i64) -> Result<String, BridgeError> {
        let (document, lt) = self.text_at_frame(frame)?;
        Ok(match (&document.number, &document.keys) {
            (Some(_), _) => self.shown_text_at(frame)?.words,
            (None, Some(keys)) => keys.word_at(lt.to_f64()).to_owned(),
            (None, None) => document.text,
        })
    }

    /// Type `text` at comp frame `frame`: a held key there when the words are
    /// keyed, otherwise the words themselves. One undo step.
    #[frb(sync)]
    pub fn set_text_key_at(&self, frame: i64, text: String) -> Result<(), BridgeError> {
        let (mut document, lt) = self.text_at_frame(frame)?;
        match document.keys.take() {
            Some(keys) => {
                document.keys = Some(Box::new(keys.with_word_at(lt, &text)));
                document.expression = None;
                document
                    .extra
                    .remove(lumit_core::expression::script::SLOT_KEY);
            }
            None => document.text = text,
        }
        self.put_text_document(document)
    }

    /// The stopwatch on: the words held from comp frame `frame`.
    #[frb(sync)]
    pub fn start_text_keys(&self, frame: i64) -> Result<(), BridgeError> {
        let (mut document, lt) = self.text_at_frame(frame)?;
        if document.keys.is_some() {
            return Ok(());
        }
        document.keys = Some(Box::new(TextKeys::start(&document.text, lt)));
        self.put_text_document(document)
    }

    /// The stopwatch off: the words shown at comp frame `frame` are kept.
    #[frb(sync)]
    pub fn stop_text_keys(&self, frame: i64) -> Result<(), BridgeError> {
        let (mut document, lt) = self.text_at_frame(frame)?;
        let Some(keys) = document.keys.take() else {
            return Ok(());
        };
        document.text = keys.stop(lt.to_f64());
        self.put_text_held(document)
    }

    #[frb(sync)]
    pub fn shown_text_at(&self, frame: i64) -> Result<BridgeShownText, BridgeError> {
        let doc = self.document()?;
        let comp = doc.comp(self.comp_id).ok_or(BridgeError::InvalidComp)?;
        let layer = comp
            .layers
            .iter()
            .find(|l| l.id == self.layer_id)
            .ok_or(BridgeError::InvalidLayer)?;
        let LayerKind::Text { document } = &layer.kind else {
            return Err(BridgeError::NotText);
        };
        let clocks = lumit_core::group::retime::GroupClocks::new(comp);
        let comp_time =
            lumit_core::group::retime::moment_shown(comp, &clocks, self.layer_id, frame)
                .ok_or(BridgeError::InvalidTime)?
                .0
                .to_f64();
        let context = lumit_core::expression::ExpressionContext {
            document: doc.clone(),
            comp: Some(self.comp_id),
            layer: Some(self.layer_id),
            comp_time,
            current_depth: 0,
            inputs: None,
        };
        let (words, _, [dx, dy]) =
            lumit_core::captions::show::spoken(document, std::sync::Arc::new(context));
        Ok(BridgeShownText {
            words: words.into_owned(),
            dx,
            dy,
        })
    }

    #[frb(sync)]
    pub fn start_text_number(&self, frame: i64) -> Result<(), BridgeError> {
        let (mut document, lt) = self.text_at_frame(frame)?;
        if document.number.is_some() {
            return Ok(());
        }
        let number = TextNumber::start(match &document.keys {
            Some(keys) => keys.word_at(lt.to_f64()),
            None => &document.text,
        });
        document.number = Some(Box::new(number));
        self.put_text_document(document)
    }

    #[frb(sync)]
    pub fn stop_text_number(&self) -> Result<(), BridgeError> {
        let (mut document, _) = self.text_at_frame(0)?;
        if document.number.take().is_none() {
            return Ok(());
        }
        self.put_text_document(document)
    }
}
