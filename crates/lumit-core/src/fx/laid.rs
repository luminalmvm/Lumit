const FROM_THE_MIDDLE: [&str; 11] = [
    "dof_pro",
    "hologram",
    "holographic_foil",
    "lens_aberrations",
    "lens_dirt",
    "lens_flare",
    "lens_scatter",
    "light_rays",
    "shake",
    "vegas",
    "venetian_blinds",
];

#[must_use]
pub fn measured_from_the_middle(match_name: &str) -> bool {
    FROM_THE_MIDDLE.contains(&match_name)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Laid {
    pub corner: [u32; 2],
    pub inset: [u32; 2],
    pub past: [u32; 2],
}

impl Laid {
    #[must_use]
    pub fn at(corner: [u32; 2]) -> Self {
        Laid {
            corner,
            ..Laid::default()
        }
    }

    #[must_use]
    pub fn with_room(self, room: [u32; 2]) -> Self {
        Laid {
            inset: [0, 1].map(|k| self.inset[k] + room[k]),
            past: [0, 1].map(|k| self.past[k] + room[k]),
            ..self
        }
    }

    #[must_use]
    pub fn lean(&self) -> [i32; 2] {
        [0, 1].map(|k| self.past[k].cast_signed() - self.inset[k].cast_signed())
    }

    pub fn feed(&self, feed: &mut dyn FnMut(&[u8])) {
        let pairs = [
            (&b"corner/"[..], self.corner),
            (&b"inset/"[..], self.inset),
            (&b"past/"[..], self.past),
        ];
        for (name, pair) in pairs.into_iter().filter(|(_, pair)| *pair != [0, 0]) {
            feed(name);
            for n in pair {
                feed(&n.to_le_bytes());
            }
        }
    }
}
