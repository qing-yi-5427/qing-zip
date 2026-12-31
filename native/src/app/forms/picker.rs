//! A chooser carries the type of selection and its destination. A complete
//! recovery path must never be split into an archive form's two fields.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum Picker {
    Vault,
    Files,
    SourceFolder,
    File,
    Editor,
    Directory,
    Destination,
    Recovery,
    Volumes,
    NewParent,
    Archive,
    Copy,
    Repair,
    Combined,
}

#[derive(Debug, PartialEq, Eq)]
enum Selection {
    Nothing,
    Sources(Vec<String>),
    Parent(String),
    Output { folder: String, name: String },
    Field(Key, String),
}

impl Picker {
    pub(in crate::app) fn label(self) -> &'static str {
        match self {
            Self::Vault => "从密码本选择",
            Self::Files => "选择多个文件",
            Self::SourceFolder => "选择文件夹",
            Self::File => "选择文件",
            Self::Editor => "选择外部编辑器",
            Self::Directory | Self::Destination => "选择输出目录",
            Self::Recovery => "选择恢复目录",
            Self::Volumes => "选择分卷文件夹",
            Self::NewParent => "选择上级文件夹",
            Self::Archive | Self::Copy | Self::Combined => "选择文件名",
            Self::Repair => "选择修复后的文件名",
        }
    }
    pub(super) fn symbol(self) -> &'static str {
        match self {
            Self::Vault => "key",
            Self::File | Self::Editor | Self::Files => "file",
            Self::Archive | Self::Copy | Self::Combined | Self::Repair => "save",
            Self::Directory
            | Self::Destination
            | Self::SourceFolder
            | Self::NewParent
            | Self::Volumes
            | Self::Recovery => "open",
        }
    }
    fn suggestion(self, f: &Form, cx: &App) -> String {
        match self {
            Self::Archive | Self::Copy => {
                output_hint(&f.value("directory", cx), &f.value("filename", cx))
            }
            Self::Repair | Self::Combined => f.value("dest", cx),
            _ => String::new(),
        }
    }
    fn choose(
        self,
        format: String,
        suggestion: String,
        source: String,
    ) -> Result<Vec<String>, String> {
        let path = match self {
            Self::Files => return desktop::try_pick_files_for_zip(),
            Self::File => desktop::try_pick_file(),
            Self::Editor => {
                return Ok(qing_desktop::editor_process::pick_editor()?
                    .into_iter()
                    .collect());
            }
            Self::Archive => desktop::try_pick_archive_save(format, Some(suggestion)),
            Self::Repair | Self::Copy => desktop::try_pick_copy_save(suggestion),
            Self::Combined => desktop::try_pick_combined_output(source, suggestion),
            Self::Directory
            | Self::Destination
            | Self::Recovery
            | Self::NewParent
            | Self::Volumes
            | Self::SourceFolder => desktop::try_pick_folder(),
            Self::Vault => return Err("请从密码本中选择。".into()),
        }?;
        Ok(if path.is_empty() {
            Vec::new()
        } else {
            vec![path]
        })
    }
    fn selection(self, mut files: Vec<String>) -> Selection {
        if files.is_empty() {
            return Selection::Nothing;
        }
        if matches!(self, Self::Files | Self::SourceFolder) {
            return Selection::Sources(files);
        }
        let Some(value) = files.pop().filter(|s| !s.is_empty()) else {
            return Selection::Nothing;
        };
        match self {
            Self::NewParent => Selection::Parent(value),
            Self::Archive | Self::Copy => Selection::Output {
                folder: parent(&value),
                name: leaf(&value).into(),
            },
            Self::Combined | Self::Repair | Self::Destination => Selection::Field("dest", value),
            Self::Directory => Selection::Field("directory", value),
            Self::Recovery => Selection::Field("recovery", value),
            Self::Volumes => Selection::Field("volumes", value),
            Self::File => Selection::Field("path", value),
            Self::Editor => Selection::Field("editor", value),
            Self::Files | Self::SourceFolder | Self::Vault => Selection::Nothing,
        }
    }
}

fn output_hint(folder: &str, name: &str) -> String {
    let name = entered_path(name);
    let folder = entered_path(folder);
    if name.is_empty() || !Path::new(folder).is_absolute() || Path::new(name).is_absolute() {
        return name.to_owned();
    }
    Path::new(folder).join(name).to_string_lossy().into_owned()
}

impl Work {
    pub(in crate::app) fn pick(
        &mut self,
        picker: Picker,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if picker == Picker::Vault {
            self.vault(true, w, cx);
            return Ok(());
        }
        let f = self.form.as_ref().ok_or("对话框已关闭。")?;
        if f.busy {
            return Ok(());
        }
        let format = f.get("format").to_owned();
        let source = f.value("path", cx);
        let hint = picker.suggestion(f, cx);
        self.dialog_task(
            w,
            cx,
            move || picker.choose(format, hint, source),
            move |v, files, w, cx| match picker.selection(files) {
                Selection::Nothing => {}
                Selection::Parent(value) => v.choose_recovery_parent(&value, cx),
                Selection::Sources(files) => v.add_sources(files, w, cx),
                Selection::Output { folder, name } => {
                    let Some(f) = v.form.as_mut() else { return };
                    f.set("directory", folder, cx);
                    f.set("filename", name, cx);
                    if picker == Picker::Archive {
                        f.flags.insert("explicit-folder", true);
                        v.creation_changed("filename", cx);
                    }
                }
                Selection::Field(key, value) => {
                    let Some(f) = v.form.as_mut().filter(|f| f.fields.contains_key(key)) else {
                        return;
                    };
                    f.set(key, value, cx);
                    v.field_changed(key, w, cx);
                }
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Picker, Selection, output_hint};

    #[test]
    fn absolute_outputs_and_full_width_spacing_survive_suggestions() {
        let folder = r"D:\资料　";
        let name = "月报　.zip";
        assert_eq!(output_hint(folder, name), r"D:\资料　\月报　.zip");
        assert_eq!(
            output_hint(folder, r#""E:\另外\文件.7z""#),
            r"E:\另外\文件.7z"
        );
        assert_eq!(output_hint("relative", name), name);
        assert_eq!(output_hint(folder, ""), "");
    }

    #[test]
    fn distinct_picker_targets_do_not_create_hidden_form_values() {
        let saved = r"D:\资料　\报告.zip";
        for picker in [Picker::Archive, Picker::Copy] {
            assert_eq!(
                picker.selection(vec![saved.into()]),
                Selection::Output {
                    folder: r"D:\资料　".into(),
                    name: "报告.zip".into(),
                }
            );
            assert_ne!(picker.symbol(), Picker::Directory.symbol());
        }
        for picker in [Picker::Repair, Picker::Combined] {
            assert_eq!(
                picker.selection(vec![saved.into()]),
                Selection::Field("dest", saved.into())
            );
        }
        let editor = r"C:\文本 工具\编辑器.exe";
        assert_eq!(
            Picker::Editor.selection(vec![editor.into()]),
            Selection::Field("editor", editor.into())
        );
        assert_ne!(Picker::Editor.symbol(), Picker::SourceFolder.symbol());
    }

    #[test]
    fn cancelling_any_system_picker_leaves_the_draft_alone() {
        for picker in [
            Picker::Files,
            Picker::SourceFolder,
            Picker::File,
            Picker::Editor,
            Picker::Directory,
            Picker::Destination,
            Picker::Recovery,
            Picker::Volumes,
            Picker::NewParent,
            Picker::Archive,
            Picker::Copy,
            Picker::Repair,
            Picker::Combined,
        ] {
            assert_eq!(picker.selection(Vec::new()), Selection::Nothing);
        }
    }
}
