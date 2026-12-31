//! Attach a creation error to the enabled input which caused it. Never
//! infer the destination from translated text or copy a field's value.
use super::*;

pub(super) struct InputError {
    key: Key,
    pub(super) message: String,
}

impl InputError {
    pub(super) fn new(key: Key, message: impl Into<String>) -> Self {
        Self {
            key,
            message: message.into(),
        }
    }
}

impl Form {
    pub(super) fn indicate(&mut self, issue: InputError, w: &mut Window, cx: &mut App) -> String {
        let key = issue.key;
        if let Some(field) = self.fields.get(key) {
            if let Some((flag, true)) = self.lines.iter().find_map(|line| match line.part {
                Part::Input(id, ..) if id == key => line.when,
                _ => None,
            }) {
                self.flags.insert(flag, true);
            }
            if self.enabled_parameter(key) {
                self.field_error = Some((key, issue.message.clone()));
                self.error_viewport.set(None);
                field.update(cx, |field, cx| field.focus(w, cx, true));
            }
        }
        issue.message
    }

    pub(in crate::app::forms) fn invalid_input(&self) -> Option<Key> {
        let (key, message) = self.field_error.as_ref()?;
        (*message == self.error && self.enabled_parameter(key)).then_some(*key)
    }
}
