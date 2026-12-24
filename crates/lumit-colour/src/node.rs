use crate::op::Direction;

#[derive(Debug, Clone, Default)]
pub(crate) enum Node {
    #[default]
    Empty,
    Scalar(String),
    Seq(Vec<Tagged>),
    Map(Vec<(String, Tagged)>),
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Tagged {
    pub(crate) tag: Option<String>,
    pub(crate) node: Node,
}

impl Tagged {
    pub(crate) fn scalar(&self) -> Option<&str> {
        match &self.node {
            Node::Scalar(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub(crate) fn seq(&self) -> &[Tagged] {
        match &self.node {
            Node::Seq(items) => items,
            _ => &[],
        }
    }

    pub(crate) fn entries(&self) -> &[(String, Tagged)] {
        match &self.node {
            Node::Map(entries) => entries,
            _ => &[],
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Tagged> {
        self.entries()
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    pub(crate) fn string(&self, key: &str) -> Option<String> {
        self.get(key).and_then(Tagged::scalar).map(str::to_string)
    }

    pub(crate) fn number(&self, key: &str) -> Option<f32> {
        self.get(key)
            .and_then(Tagged::scalar)
            .and_then(|s| s.trim().parse::<f32>().ok())
    }

    pub(crate) fn says(&self, key: &str, word: &str) -> bool {
        self.get(key)
            .and_then(Tagged::scalar)
            .is_some_and(|s| s.eq_ignore_ascii_case(word))
    }

    pub(crate) fn bool(&self, key: &str) -> bool {
        matches!(
            self.get(key).and_then(Tagged::scalar),
            Some("true" | "yes" | "on")
        )
    }

    pub(crate) fn triple(&self, key: &str, default: f32) -> [f32; 3] {
        let Some(value) = self.get(key) else {
            return [default; 3];
        };
        if let Some(one) = value.scalar().and_then(|s| s.trim().parse::<f32>().ok()) {
            return [one; 3];
        }
        let items: Vec<f32> = value
            .seq()
            .iter()
            .filter_map(|t| t.scalar())
            .filter_map(|s| s.trim().parse::<f32>().ok())
            .collect();
        match items.as_slice() {
            [r, g, b] | [r, g, b, _] => [*r, *g, *b],
            [one] => [*one; 3],
            _ => [default; 3],
        }
    }

    pub(crate) fn number64(&self, key: &str) -> Option<f64> {
        self.get(key)
            .and_then(Tagged::scalar)
            .and_then(|s| s.trim().parse::<f64>().ok())
    }

    pub(crate) fn floats64(&self, key: &str) -> Vec<f64> {
        self.get(key)
            .map(|v| {
                v.seq()
                    .iter()
                    .filter_map(|t| t.scalar())
                    .filter_map(|s| s.trim().parse::<f64>().ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn floats(&self, key: &str) -> Vec<f32> {
        self.get(key)
            .map(|v| {
                v.seq()
                    .iter()
                    .filter_map(|t| t.scalar())
                    .filter_map(|s| s.trim().parse::<f32>().ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn string_list(&self, key: &str, separators: &[char]) -> Vec<String> {
        let Some(value) = self.get(key) else {
            return Vec::new();
        };
        if let Some(text) = value.scalar() {
            return text
                .split(|c| separators.contains(&c))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
        }
        value
            .seq()
            .iter()
            .filter_map(|t| t.scalar())
            .map(str::to_string)
            .collect()
    }

    pub(crate) fn direction(&self) -> Direction {
        match self.string("direction").as_deref() {
            Some("inverse") => Direction::Inverse,
            _ => Direction::Forward,
        }
    }
}
