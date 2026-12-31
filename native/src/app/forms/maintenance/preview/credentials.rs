//! Opening a member and stepping from one image to another have different
//! credential scopes. An empty handoff must never fall back to a tab value.
use super::{App, Form, Part, PreviewState};

pub(super) enum PreviewInput {
    Initial,
    Adjacent(Option<String>),
}

impl PreviewInput {
    fn adjacent(
        state: PreviewState,
        protected: bool,
        decoded: bool,
        read: impl FnOnce() -> Option<String>,
    ) -> Self {
        if protected && decoded && !state.hidden() {
            Self::Adjacent(read())
        } else {
            Self::Adjacent(None)
        }
    }

    pub(super) fn for_member(self, tab: Option<String>) -> String {
        match self {
            Self::Initial => tab,
            Self::Adjacent(current) => current,
        }
        .unwrap_or_default()
    }
}

impl Form {
    pub(super) fn next_image_input(&self, next_encrypted: bool, cx: &App) -> PreviewInput {
        // The image and policy are installed together only after a successful
        // read. Editing or choosing a credential clears both before another
        // read, as does starting a reload that might fail or get cancelled.
        let protected = next_encrypted && self.fields.contains_key("password");
        let decoded = !self.busy
            && self.error.is_empty()
            && self.values.contains_key("preview-policy")
            && self
                .lines
                .iter()
                .any(|line| matches!(&line.part, Part::Image(Some(_), ..)));
        PreviewInput::adjacent(self.preview_state, protected, decoded, || {
            self.credential(cx)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{PreviewInput, PreviewState};

    #[test]
    fn image_navigation_does_not_read_unconfirmed_inputs_or_reuse_the_tab_fallback() {
        for (state, protected, decoded) in [
            (PreviewState::Visible, true, false),
            (PreviewState::Visible, false, true),
            (PreviewState::Checking, true, true),
            (PreviewState::Covered, true, true),
        ] {
            let input = PreviewInput::adjacent(state, protected, decoded, || {
                panic!("an unverified field must not be read")
            });
            assert!(input.for_member(Some("tab".into())).is_empty());
        }
    }

    #[test]
    fn image_navigation_keeps_only_the_decoded_protected_members_confirmed_input() {
        let tab = || Some("initial".to_owned());
        assert_eq!(PreviewInput::Initial.for_member(tab()), "initial");
        let verified = PreviewInput::adjacent(PreviewState::Visible, true, true, || {
            Some("confirmed".to_owned())
        });
        assert_eq!(verified.for_member(tab()), "confirmed");
        let empty = PreviewInput::adjacent(PreviewState::Visible, true, true, || None);
        assert!(empty.for_member(tab()).is_empty());
    }
}
