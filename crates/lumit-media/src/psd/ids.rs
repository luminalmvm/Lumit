use std::io::{Read, Seek};

use super::{Note, PsdDocument, PsdLayer, Reader};
use crate::MediaError;

pub(super) fn note<R: Read + Seek>(
    r: &mut Reader<R>,
    key: &[u8; 4],
    len: u64,
    notes: &mut Vec<(String, Note)>,
) -> Result<(), MediaError> {
    if key == b"lyid" && len >= 4 {
        notes.push(("lyid".to_owned(), Note::Number(f64::from(r.u32()?))));
    }
    Ok(())
}

impl PsdLayer {
    #[must_use]
    pub fn id(&self) -> Option<u32> {
        self.number("lyid").map(|n| n as u32)
    }
}

impl PsdDocument {
    #[must_use]
    pub fn place_of(&self, (place, id): (u32, Option<u32>)) -> usize {
        let place = place as usize;
        let has = |layer: &PsdLayer| id.is_some() && layer.id() == id;
        if self.layers.get(place).is_some_and(has) {
            return place;
        }
        self.layers.iter().position(has).unwrap_or(place)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use crate::psd::fixture::{document, Layer};
    use crate::psd::read_layer;

    #[test]
    fn a_layer_is_followed_by_its_id_when_the_file_moves_it() {
        let red = [255, 0, 0, 255];
        let mut wanted = Layer::solid("Wanted", [0, 0, 1, 1], red);
        wanted.blocks.push((*b"lyid", 7u32.to_be_bytes().to_vec()));
        let other = Layer::solid("Other", [0, 0, 1, 1], [0, 0, 255, 255]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("art.psd");
        std::fs::write(&path, document(1, 1, 8, &[other, wanted])).unwrap();

        assert_eq!(
            read_layer(&path, (0, Some(7), false), None).unwrap().rgba,
            red
        );
        assert_eq!(
            read_layer(&path, (1, Some(9), false), None).unwrap().rgba,
            red
        );
        assert_eq!(read_layer(&path, (1, None, false), None).unwrap().rgba, red);
    }
}
