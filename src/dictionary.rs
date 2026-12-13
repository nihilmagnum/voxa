#[derive(Default)]
pub struct Dictionary {
    entries: Vec<String>,
}

impl Dictionary {
    pub fn from_lines(text: &str) -> Self {
        let entries = text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        Self { entries }
    }

    pub fn terms(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(String::as_str)
    }

    pub fn apply(&self, mut text: String) -> String {
        for entry in &self.entries {
            let Ok(pattern) = regex::Regex::new(&format!(r"(?i){}", regex::escape(entry))) else {
                continue;
            };
            let mut result = String::new();
            let mut start = 0;
            for hit in pattern.find_iter(&text) {
                let left = text[..hit.start()].chars().next_back();
                let right = text[hit.end()..].chars().next();
                if left.is_some_and(is_identifier) || right.is_some_and(is_identifier) {
                    continue;
                }
                result.push_str(&text[start..hit.start()]);
                result.push_str(entry);
                start = hit.end();
            }
            if start != 0 {
                result.push_str(&text[start..]);
                text = result;
            }
        }
        text
    }
}

fn is_identifier(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '#' | '+')
}
