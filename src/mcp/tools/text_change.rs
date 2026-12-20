//! Common contract for issue descriptions, page bodies and comments. Never
//! infer a whole-body overwrite from a missing search string (GitHub #64).

use crate::db::queries;
use crate::error::LificError;

pub(super) struct TextInput {
    pub field: Option<String>,
    pub old_string: Option<String>,
    pub new_string: Option<String>,
    pub replace_all: Option<bool>,
    pub overwrite: Option<bool>,
}

pub(super) enum TextChange {
    Keep,
    Overwrite(String),
    Edit {
        field: &'static str,
        old: String,
        new: String,
        all: bool,
    },
}

impl TextInput {
    /// Validate the requested mode before any other part of a combined
    /// update can take effect. Matching needs the authorized row.
    pub fn validate(
        self,
        body_name: &'static str,
        body: Option<String>,
        title_supplied: bool,
        expected_seq: Option<i64>,
    ) -> Result<TextChange, String> {
        let overwrite = self.overwrite.unwrap_or(false);
        if let Some(text) = body {
            if self.old_string.is_some()
                || self.new_string.is_some()
                || self.field.is_some()
                || self.replace_all.is_some()
            {
                return Err(format!(
                    "Do not mix {body_name} with old_string, new_string, field or replace_all. Choose one text mode."
                ));
            }
            if !overwrite || expected_seq.is_none() {
                return Err(format!(
                    "{body_name} replaces the whole body. Pass overwrite=true and expected_seq from the record you read, or omit {body_name} and pass old_string and new_string for an exact edit."
                ));
            }
            return Ok(TextChange::Overwrite(text));
        }
        if overwrite {
            return Err(format!(
                "overwrite=true requires {body_name} and expected_seq, not an exact edit."
            ));
        }
        let (old, new) = match (self.old_string, self.new_string) {
            (None, None) if self.field.is_none() && self.replace_all.is_none() => {
                return Ok(TextChange::Keep);
            }
            (Some(old), Some(new)) => (old, new),
            _ => return Err("Exact edits need both old_string and new_string. Only use field and replace_all with that pair.".into()),
        };
        let (field, old, new) = match self.field.as_deref().unwrap_or(body_name) {
            "title" if title_supplied => {
                return Err("Cannot set title and edit field='title' in the same call.".into());
            }
            "title" => ("title", old, new),
            name if name == body_name => (
                body_name,
                queries::unescape_text(&old),
                queries::unescape_text(&new),
            ),
            other => {
                return Err(format!(
                    "invalid field '{other}'; expected '{body_name}' or 'title'"
                ));
            }
        };
        Ok(TextChange::Edit {
            field,
            old,
            new,
            all: self.replace_all.unwrap_or(false),
        })
    }
}

/// Only the fields to write. Never send a stale copy of an untouched body.
pub(super) struct TextPatch {
    pub title: Option<String>,
    pub body: Option<String>,
    pub replaced: Option<(&'static str, usize)>,
}

impl TextChange {
    pub fn source(&self) -> queries::TextSource {
        match self {
            Self::Edit { .. } => queries::TextSource::ExactEdit,
            Self::Keep | Self::Overwrite(_) => queries::TextSource::Client,
        }
    }

    pub fn apply(
        self,
        title: Option<String>,
        current_title: &str,
        current_body: &str,
    ) -> Result<TextPatch, LificError> {
        let mut patch = TextPatch {
            title,
            body: None,
            replaced: None,
        };
        match self {
            Self::Keep => {}
            Self::Overwrite(body) => patch.body = Some(body),
            Self::Edit {
                field,
                old,
                new,
                all,
            } => {
                let (current, target) = if field == "title" {
                    (current_title, &mut patch.title)
                } else {
                    (current_body, &mut patch.body)
                };
                let (text, count) = super::apply_edit(current, &old, &new, all)?;
                *target = Some(text);
                patch.replaced = Some((field, count));
            }
        }
        Ok(patch)
    }
}
