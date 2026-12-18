use std::fmt;

/// A forbidden dependency, identified by the file it is in and the dependency it names.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub path: String,
    pub dependency: String,
    pub line: usize,
    pub rule: &'static str,
}

impl fmt::Display for Finding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}: {} ({})", self.path, self.line, self.rule, self.dependency)
    }
}
