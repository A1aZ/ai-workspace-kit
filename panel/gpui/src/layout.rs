#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    pub(crate) columns: usize,
    pub(crate) inline_ticket: bool,
}

impl Layout {
    pub(crate) fn for_width(width: f32) -> Self {
        let columns = if width >= 800.0 { 2 } else { 1 };
        Self {
            columns,
            inline_ticket: width >= 540.0 * columns as f32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Layout;

    #[test]
    fn stacks_ticket_controls_in_narrow_cards() {
        for width in [320.0, 360.0, 420.0, 539.0] {
            assert_eq!(
                Layout::for_width(width),
                Layout {
                    columns: 1,
                    inline_ticket: false
                }
            );
        }
    }

    #[test]
    fn uses_available_width_for_ticket_controls_or_two_project_columns() {
        assert_eq!(
            Layout::for_width(540.0),
            Layout {
                columns: 1,
                inline_ticket: true
            }
        );
        assert_eq!(
            Layout::for_width(600.0),
            Layout {
                columns: 1,
                inline_ticket: true
            }
        );
        assert_eq!(
            Layout::for_width(799.0),
            Layout {
                columns: 1,
                inline_ticket: true
            }
        );
        assert_eq!(
            Layout::for_width(800.0),
            Layout {
                columns: 2,
                inline_ticket: false
            }
        );
        assert_eq!(
            Layout::for_width(900.0),
            Layout {
                columns: 2,
                inline_ticket: false
            }
        );
        assert_eq!(
            Layout::for_width(1080.0),
            Layout {
                columns: 2,
                inline_ticket: true
            }
        );
    }
}
