use rnix::TextRange;

pub struct SourceMap {
    source: String,
    line_starts: Vec<usize>,
}

impl SourceMap {
    pub fn new(source: &str) -> Self {
        let mut line_starts = vec![0];
        for (i, c) in source.char_indices() {
            if c == '\n' {
                line_starts.push(i + 1);
            }
        }
        Self { source: source.to_string(), line_starts }
    }

    pub fn location(&self, range: TextRange) -> String {
        let start = usize::from(range.start());
        let line = self.line_starts.partition_point(|&pos| pos <= start).saturating_sub(1);
        let col = start - self.line_starts[line];
        format!("{}:{}", line + 1, col + 1)
    }

    pub fn snippet(&self, range: TextRange) -> String {
        let start = usize::from(range.start());
        let end = usize::from(range.end()).min(self.source.len());
        self.source.get(start..end).unwrap_or("").to_string()
    }
}

pub type Span = Option<TextRange>;
