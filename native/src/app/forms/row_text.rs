use super::caption;

/// Only the intake, pending-node and conflict reports insert line breaks
/// between pre-sanitized fields. Never treat a raw filename as a report.
#[derive(Clone, Copy)]
pub(super) enum RowText {
    Literal,
    /// A literal member label over its full container path.
    Location,
    Report,
}

impl RowText {
    pub(super) fn path_label(self, kind: &super::FormType) -> bool {
        matches!(self, Self::Location)
            || matches!(self, Self::Report)
                && matches!(
                    kind,
                    super::FormType::Job(_) | super::FormType::DeepRecords(_)
                )
    }

    pub(super) fn subtitle(self, detail: &str) -> &str {
        match self {
            Self::Literal | Self::Location => detail,
            Self::Report => detail
                .split_once('\n')
                .map_or(detail, |(summary, _)| summary),
        }
    }

    pub(super) fn expanded(self, detail: &str) -> String {
        match self {
            Self::Literal | Self::Location => caption(detail),
            Self::Report => detail
                .split('\n')
                .map(caption)
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_report_separators_can_create_display_lines() {
        let path = caption("资料\n伪造\u{2028}说明\u{2029}\u{202e}x.zip");
        let report = format!("位置    {path}\n包内    21 B\n已有    33 B");
        assert_eq!(
            RowText::Report.subtitle(&report),
            "位置    资料�伪造�说明��x.zip"
        );
        assert_eq!(RowText::Report.expanded(&report), report);
        assert_eq!(RowText::Literal.expanded("a\nb\r\nc"), "a�b��c");
        assert_eq!(RowText::Location.expanded("a\nb\r\nc"), "a�b��c");
        assert_eq!(RowText::Location.subtitle("a › b.zip"), "a › b.zip");
        assert_eq!(RowText::Report.expanded("a\rb\nx\u{2066}"), "a�b\nx�");
    }
}
