//! Data lifetime and focus for modal sheets. The focused draft is retained
//! while a child sheet (review, picker, confirmation) is on top. Every async
//! return is checked against the original sheet and input generation.
use super::*;
use std::borrow::Cow;
use std::collections::BTreeMap;
mod create;
pub(super) use create::Creation;
mod details;
mod dialogs;
mod exit;
mod picker;
pub(super) use picker::Picker;
mod extract;
mod intake;
mod intake_drop;
pub(super) use intake_drop::DropZone;
mod layout;
mod row_text;
use row_text::RowText;
mod maintenance;
pub(super) mod save_as;
mod sources;
mod tools;
mod vault;

/// Ignore ASCII padding around a pasted full path, including one balanced
/// pair of Explorer-style quotes. Other whitespace may be part of a Windows
/// filename. Do not silently turn malformed quotes into a different path.
fn entered_path(input: &str) -> &str {
    let text = input.trim_ascii();
    text.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(text)
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn paths_preserve_non_ascii_spacing_and_unbalanced_quotes() {
    assert_eq!(entered_path(" \t\"D:\\部署　\"\r\n"), "D:\\部署　");
    assert_eq!(entered_path("\u{a0}成本\u{a0}"), "\u{a0}成本\u{a0}");
    assert_eq!(entered_path("\"D:\\部署"), "\"D:\\部署");
    assert_eq!(entered_path("\"\"D:\\部署\"\""), "\"D:\\部署\"");
    assert_eq!(entered_path("  \"\""), "");
}

type Key = &'static str;
type Options = Vec<(String, String)>;
fn options(entries: &[(&str, &str)]) -> Options {
    entries
        .iter()
        .map(|(v, label)| (v.to_string(), label.to_string()))
        .collect()
}

#[derive(Clone)]
pub(super) enum FormType {
    Message,
    IncompleteGroup,
    ShellDefaults(shell_queue::DefaultsReview),
    Path,
    SourcePath,
    Volume,
    Create,
    CreatePlan,
    Alias(usize),
    Extract,
    Folders(String),
    Password(u64),
    Job(u64),
    DeepRecords(Option<Box<qing_zip::ui::accessibility::SavedFocus>>),
    Exit {
        accepted: Option<u64>,
        receiving: bool,
        jobs: Vec<u64>,
    },
    ExitOutputs,
    ExitPaused(Vec<u64>),
    ClearRecent,
    Confirm(Box<(Ticket, Intent)>),
    Mask(bool),
    Maintenance(Key),
    SaveCopy(Box<save_as::CopySource>),
    Tool(Key),
    Intake,
    Preview,
    Columns,
    Vault,
}

enum Part {
    Inline(Vec<Line>, f32),
    Section(String),
    Activity(u64),
    Outcome(&'static str, String),
    Formats(String, Vec<String>),
    Text(String),
    Preformatted(String),
    Note(String),
    Warning(String),
    Pair(String, String),
    Destination,
    Input(Key, String, Option<Picker>),
    Choice(Key, String),
    Check(Key, String),
    Buttons(Vec<(Action, String, Key)>),
    Table(RowText),
    Algorithms,
    PreviewMetadata(String),
    TextPreview(Box<maintenance::preview::TextPane>),
    Button(Action, String, Key, Kind),
    Sources,
    Image(Option<Arc<RenderImage>>, u32, u32),
}
struct Line {
    part: Part,
    when: Option<(Key, bool)>,
}
pub(super) struct Form {
    pub(super) id: u64,
    generation: u64,
    time_edits: [bool; qing_zip::preferences::TIME_KEYS.len()],
    kind: FormType,
    title: String,
    submit: String,
    cancel: String,
    destructive: bool,
    width: f32,
    pub(super) error: String,
    // Keep a validation message beside its field only while that exact
    // rejection is current. Other errors stay in the pinned footer.
    field_error: Option<(Key, String)>,
    error_viewport: std::cell::Cell<Option<(f32, f32)>>,
    pub(super) busy: bool,
    // A confirmed write must reach a terminal outcome before its owner can
    // change, close or be covered by another dialog.
    pub(super) writing: bool,
    projection: u64,
    location: Option<Box<extract::Location>>,
    folder_check: Option<Task<()>>,
    focus: Option<Key>,
    pub(super) return_to_tool_search: bool,
    scroll: ScrollArea,
    list_scroll: ScrollArea,
    lines: Vec<Line>,
    algorithms: Vec<(String, bool)>,
    rows: Vec<(String, String)>,
    conflicts: Box<[extract::Comparison]>,
    manifest: Option<Arc<jobs::Manifest>>,
    extraction_receipt: Option<details::Records>,
    impact: Option<Box<qing_model::SelectionImpact>>,
    recovery: Option<Box<qing_zip::batch::holds::RecoveryList>>,
    selected: Option<usize>,
    fields: BTreeMap<Key, Entity<Field>>,
    options: BTreeMap<Key, Options>,
    values: BTreeMap<Key, String>,
    flags: BTreeMap<Key, bool>,
    pub(super) sources: Vec<String>,
    source_icons: intake_drop::SourceIcons,
    intake: sources::Sources,
    aliases: Vec<String>,
    sources_scroll: UniformListScrollHandle,
    tab: Option<u64>,
    ticket: Option<Box<Ticket>>,
    tasks: Vec<Ticket>,
    data: Value,
    parent: Option<Box<Form>>,
    cancel_task: Option<Arc<std::sync::atomic::AtomicBool>>,
    copying: Option<details::CopyWatch>,
    preview_state: maintenance::preview::PreviewState,
    images: Option<maintenance::preview::Sequence>,
    theme: Palette,
}
impl Form {
    pub(super) fn displays_job(&self, job: u64) -> bool {
        matches!(self.kind, FormType::Job(id) if id == job)
    }
    fn release_images(&mut self, w: &mut Window) {
        for line in &mut self.lines {
            if let Part::Image(texture, ..) = &mut line.part
                && let Some(image) = texture.take()
            {
                let _ = w.drop_image(image);
            }
        }
    }
    fn find_mut(&mut self, id: u64) -> Option<&mut Form> {
        if self.id == id {
            Some(self)
        } else {
            self.parent.as_deref_mut()?.find_mut(id)
        }
    }
    fn add(&mut self, p: Part) {
        self.lines.push(Line {
            part: p,
            when: None,
        });
    }
    /// Retain each control's focus, visibility and keyboard rules when a
    /// row stacks on a narrow display.
    fn inline(&mut self, min_width: f32, add: impl FnOnce(&mut Self)) {
        let start = self.lines.len();
        add(self);
        let items = self.lines.split_off(start);
        self.add(Part::Inline(items, min_width));
    }
    fn shortcuts(&mut self, items: impl IntoIterator<Item = (Action, Key, Key)>) {
        self.add(Part::Buttons(
            items
                .into_iter()
                .map(|(a, name, sym)| (a, name.into(), sym))
                .collect(),
        ));
    }
    fn image_rows(&self) -> Option<&maintenance::preview::Sequence> {
        self.images
            .as_ref()
            .filter(|sequence| sequence.is_chooser())
    }
    fn extraction_rows(&self) -> Option<details::RecordRows<'_>> {
        self.extraction_receipt.as_ref()?.inline_rows()
    }
    fn table_len(&self) -> usize {
        if let Some(rows) = self.extraction_rows() {
            return rows.len();
        }
        if !self.conflicts.is_empty() {
            return self.conflicts.len();
        }
        if let Some(rows) = &self.manifest {
            return rows.len(self.checked("issues"));
        }
        if let Some(rows) = self.image_rows() {
            return rows.len();
        }
        self.impact
            .as_ref()
            .map_or(self.rows.len(), |set| set.len())
    }
    fn table_row(&self, i: usize) -> Option<(Cow<'_, str>, Cow<'_, str>)> {
        if let Some(rows) = self.extraction_rows() {
            return rows.row(i).map(|(a, b)| (Cow::Owned(a), Cow::Owned(b)));
        }
        if !self.conflicts.is_empty() {
            return self
                .conflicts
                .get(i)
                .map(|c| (Cow::Borrowed(c.member.as_str()), Cow::Owned(c.detail())));
        }
        if let Some(rows) = &self.manifest {
            return rows
                .row(i, self.checked("issues"))
                .map(|(title, detail)| (Cow::Borrowed(title), Cow::Borrowed(detail)));
        }
        if let Some(rows) = self.image_rows() {
            return rows
                .row(i)
                .map(|(name, detail)| (Cow::Borrowed(name), Cow::Owned(detail)));
        }
        match &self.impact {
            Some(impact) => impact
                .row(i)
                .map(|row| (Cow::Borrowed(row.leaf), Cow::Borrowed(row.name))),
            None => self
                .rows
                .get(i)
                .map(|(k, v)| (Cow::Borrowed(k.as_str()), Cow::Borrowed(v.as_str()))),
        }
    }
    fn table(&mut self, rows: Vec<(String, String)>) {
        self.table_with(rows, RowText::Literal);
    }

    fn table_with(&mut self, rows: Vec<(String, String)>, text: RowText) {
        self.rows = rows;
        self.selected = None;
        self.add(Part::Table(text));
    }
    fn index(&self) -> Result<usize, String> {
        self.selected
            .filter(|i| *i < self.rows.len())
            .ok_or("请先选择一项。".into())
    }
    fn section(&mut self, text: impl Into<String>) {
        self.add(Part::Section(text.into()));
    }
    fn text(&mut self, text: impl Into<String>) {
        self.add(Part::Text(text.into()));
    }
    fn note(&mut self, text: impl Into<String>) {
        self.add(Part::Note(text.into()));
    }
    fn warn(&mut self, text: impl Into<String>) {
        self.add(Part::Warning(text.into()));
    }
    fn pair(&mut self, label: impl Into<String>, value: impl Into<String>) {
        self.add(Part::Pair(label.into(), value.into()));
    }
    fn button(&mut self, action: Action, name: impl Into<String>, symbol: Key) {
        self.add(Part::Button(action, name.into(), symbol, Kind::Subtle));
    }
    fn check(&mut self, id: Key, name: impl Into<String>, checked: bool) {
        self.flags.insert(id, checked);
        self.add(Part::Check(id, name.into()));
    }
    fn choice(
        &mut self,
        id: Key,
        name: impl Into<String>,
        items: Options,
        selected: impl Into<String>,
    ) {
        self.values.insert(id, selected.into());
        self.options.insert(id, items);
        self.add(Part::Choice(id, name.into()));
    }
    pub fn options(&self, key: Key) -> Options {
        self.options.get(key).cloned().unwrap_or_default()
    }
    fn display(&self, id: Key) -> String {
        self.options
            .get(id)
            .and_then(|v| v.iter().find(|p| p.0 == self.get(id)))
            .map_or_else(|| "请选择".into(), |p| p.1.clone())
    }
    fn checked(&self, id: Key) -> bool {
        self.flags.get(id).copied().unwrap_or(false)
    }
    pub fn get(&self, id: Key) -> &str {
        self.values.get(id).map_or("", String::as_str)
    }
    fn value(&self, id: Key, cx: &App) -> String {
        self.fields
            .get(id)
            .map_or_else(|| self.get(id).to_owned(), |f| f.read(cx).value().into())
    }
    fn path(&self, id: Key, cx: &App) -> Result<String, String> {
        let path = entered_path(&self.value(id, cx)).to_owned();
        if path.is_empty() {
            Err("请填写路径。".to_owned())
        } else {
            Ok(path)
        }
    }
    fn set(&mut self, id: Key, value: impl Into<String>, cx: &mut App) {
        if let Some(f) = self.fields.get(id) {
            f.update(cx, |f, c| f.set(value.into(), c));
        } else {
            self.values.insert(id, value.into());
        }
        self.edited();
    }
    fn edited(&mut self) {
        self.copying = None;
        self.cancel_folder_read();
        // An incompatible policy revokes the previous choice immediately.
        // Also reject any late activation of a now-hidden checkbox.
        if !self.can_offer_recycle()
            && let Some(value) = self.flags.get_mut("recycle")
        {
            *value = false;
        }
        self.generation += 1;
        self.error.clear();
        self.field_error = None;
        self.error_viewport.set(None);
        self.busy = false;
    }
    fn show_when(&mut self, id: Key, add: impl FnOnce(&mut Self)) {
        let start = self.lines.len();
        add(self);
        for l in &mut self.lines[start..] {
            l.when = Some((id, true));
        }
    }
    fn visible(&self, line: &Line) -> bool {
        if matches!(self.kind, FormType::Tool("copies"))
            && matches!(line.part, Part::Button(Action::Dialog("open-recovery"), ..))
            && self.external_copy_path().is_none()
        {
            return false;
        }
        if matches!(line.part, Part::Check("recycle", _)) && !self.can_offer_recycle() {
            return false;
        }
        if matches!(self.kind, FormType::Extract)
            && self.checked("recycle")
            && matches!(line.when, Some(("completion", true)))
            && matches!(line.part, Part::Check("remember", _) | Part::Note(_))
        {
            return false;
        }
        if matches!(line.part, Part::Input("repair-custom", ..))
            && self.get("repair-codepage") != "custom"
        {
            return false;
        }
        if matches!(self.kind, FormType::Maintenance("add")) && !self.add_visible(&line.part) {
            return false;
        }
        if matches!(self.kind, FormType::Create) {
            match &line.part {
                Part::Input(k, _, _) | Part::Choice(k, _) | Part::Check(k, _)
                    if !self.enabled_parameter(k) =>
                {
                    return false;
                }
                _ => {}
            }
        }
        // Side effects remain visible and reversible, even with the group closed.
        if matches!(line.when, Some(("completion", true)))
            && let Part::Check(id, _) = &line.part
            && self.checked(id)
        {
            return true;
        }
        line.when
            .is_none_or(|(key, state)| self.checked(key) == state)
    }
    fn field(
        &mut self,
        id: Key,
        label: impl Into<String>,
        value: impl Into<String>,
        hint: &str,
        pick: Option<Picker>,
        cx: &mut App,
    ) {
        let secret = matches!(id, "password" | "confirm");
        let field = Field::new(cx, value.into(), hint.to_string(), secret, self.theme);
        if matches!(
            id,
            "path" | "input" | "directory" | "dest" | "filename" | "manifest" | "editor" | "source"
        ) {
            field.update(cx, |f, _| f.as_address());
        }
        if secret && self.checked("show-password") {
            field.update(cx, |f, c| f.reveal(true, c));
        }
        self.fields.insert(id, field);
        self.add(Part::Input(id, label.into(), pick));
    }
    fn password(&mut self, value: String, confirm: bool, cx: &mut App) {
        self.field(
            "password",
            "密码",
            value,
            "输入已知密码",
            Some(Picker::Vault),
            cx,
        );
        if confirm {
            self.field("confirm", "确认密码", "", "再输入一次", None, cx);
        }
        self.check("show-password", "显示密码", false);
    }
    fn credential(&self, cx: &App) -> Option<String> {
        let password = self.value("password", cx);
        (!password.is_empty()).then_some(password)
    }
    pub fn theme(&self, t: Palette, cx: &mut App) {
        for field in self.fields.values() {
            field.update(cx, |s, c| s.theme(t, c));
        }
        if let Some(parent) = &self.parent {
            parent.theme(t, cx);
        }
    }
}

impl Form {
    fn new(
        id: u64,
        tab: Option<u64>,
        theme: Palette,
        kind: FormType,
        title: impl Into<String>,
        submit: impl Into<String>,
    ) -> Self {
        Self {
            id,
            generation: 0,
            time_edits: Default::default(),
            kind,
            title: title.into(),
            submit: submit.into(),
            cancel: "取消".into(),
            destructive: false,
            width: 544.,
            busy: false,
            writing: false,
            projection: 0,
            location: None,
            folder_check: None,
            focus: None,
            return_to_tool_search: false,
            error: String::new(),
            field_error: None,
            error_viewport: Default::default(),
            scroll: ScrollArea::default(),
            list_scroll: ScrollArea::default(),
            lines: vec![],
            rows: vec![],
            conflicts: Box::default(),
            manifest: None,
            extraction_receipt: None,
            impact: None,
            recovery: None,
            algorithms: vec![],
            selected: None,
            fields: BTreeMap::new(),
            options: BTreeMap::new(),
            values: BTreeMap::new(),
            flags: BTreeMap::new(),
            sources: vec![],
            source_icons: Default::default(),
            intake: Default::default(),
            aliases: vec![],
            sources_scroll: Default::default(),
            tab,
            ticket: None,
            tasks: vec![],
            data: Value::Null,
            parent: None,
            cancel_task: None,
            copying: None,
            preview_state: Default::default(),
            images: None,
            theme,
        }
    }
}

impl Work {
    fn form(
        &mut self,
        kind: FormType,
        title: impl Into<String>,
        submit: impl Into<String>,
    ) -> Form {
        Form::new(self.id(), self.active, self.t, kind, title, submit)
    }
    fn show(&mut self, mut form: Form, w: &mut Window, cx: &mut Context<Self>) {
        if self.writing() {
            self.notify(format!("{}  ·  请稍后在任务中查看。", form.title), cx);
            return;
        }
        self.panel_return = None;
        self.popup = None;
        let id = form.id;
        for (&key, field) in &form.fields {
            cx.subscribe_in(field, w, move |v, _, event, w, cx| {
                if v.form.as_ref().is_none_or(|f| f.id != id || f.writing) {
                    return;
                }
                match event {
                    FieldEvent::Escape => v.act(Action::Dismiss, w, cx),
                    FieldEvent::Submit
                        if key == "password"
                            && v.form
                                .as_ref()
                                .is_some_and(|f| matches!(f.kind, FormType::Preview)) =>
                    {
                        v.act(Action::Dialog("preview-reload"), w, cx)
                    }
                    FieldEvent::Submit if key == "compare-result" => {
                        w.focus(&v.root);
                    }
                    FieldEvent::Submit if v.destructive_dialog() => {
                        v.announce_form("请核对操作，再选择确认按钮。", cx)
                    }
                    FieldEvent::Submit => v.act(Action::Submit, w, cx),
                    FieldEvent::Changed => {
                        if let Some(f) = &mut v.form {
                            f.edited();
                        }
                        v.field_changed(key, w, cx);
                        cx.notify();
                    }
                }
            })
            .detach();
        }
        if self.shell
            && self.waiting_compressions() > 0
            && matches!(form.kind, FormType::Create | FormType::IncompleteGroup)
        {
            form.cancel = "跳过这份".into();
        }
        if form.submit.is_empty() {
            form.cancel = if matches!(form.kind, FormType::DeepRecords(_)) {
                "返回任务".into()
            } else if matches!(form.kind, FormType::Job(id) if self.job(id).is_some_and(|job| job.running() && job.properties.is_none()))
            {
                "转到后台".into()
            } else {
                "关闭".into()
            };
        }
        if let Some(parent) = &mut self.form {
            parent.stop_copying();
        }
        form.parent = self.form.take().map(Box::new);
        let focus = form.focus;
        self.form = Some(form);
        w.focus(&self.root);
        if let Some(key) = focus {
            self.field_focus(key, w, cx);
        }
        cx.notify();
    }
    pub(crate) fn field_focus(&mut self, key: Key, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = self.form.as_ref().and_then(|f| f.fields.get(key)) {
            field.update(cx, |f, c| f.focus(w, c, true));
        }
    }
    fn field_changed(&mut self, key: Key, w: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = self.form.as_mut() else { return };
        match f.kind {
            // Vault fill calls this hook directly. Programmatic Field::set
            // deliberately emits no Changed event.
            FormType::Preview if key == "password" => f.clear_preview(w),
            FormType::Tool(tool) => self.suggest_tool(tool, key, cx),
            FormType::Job(id) if key == "compare-result" => self.compare_result(id, cx),
            FormType::Extract => self.extraction_changed(key, w, cx),
            FormType::Create => self.creation_changed(key, cx),
            FormType::Maintenance("add") => self.add_changed(key, cx),
            FormType::Volume => {
                if let Some(form) = self.form.as_mut() {
                    if let Some(stop) = form.cancel_task.take() {
                        stop.store(true, Ordering::Release);
                    }
                    if key == "volumes"
                        && let Some(field) = form.fields.get("password")
                    {
                        field.update(cx, |input, cx| {
                            input.set("", cx);
                            input.reveal(false, cx);
                        });
                        form.flags.insert("show-password", false);
                        form.flags.insert("remember-password", false);
                    }
                }
            }
            _ => {}
        }
    }
    pub(crate) fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.popup = None;
        self.panel_return = None;
        let Some(mut f) = self.form.take() else {
            return;
        };
        let mut restore_strip = false;
        match &f.kind {
            FormType::Job(id) => {
                // Properties are a bounded read. Dismissing this sheet is
                // different from sending a transfer into the background.
                if let Some(job) = self
                    .job(*id)
                    .filter(|job| job.running() && job.properties.is_some())
                    && let Err(error) = job.cancel()
                {
                    self.notify(error, cx);
                }
            }
            FormType::Password(id) => self.release_failed_listing(*id, cx),
            FormType::ShellDefaults(review) => self.shell_queue.resolve_defaults(*review, false),
            FormType::Maintenance("session-chain" | "session-chain-discard") => {
                restore_strip = self.abandon_session_close();
            }
            _ => {}
        }
        f.release_images(w);
        if let Some(stop) = f.cancel_task {
            stop.store(true, Ordering::Release);
        }
        self.form = f.parent.map(|p| *p);
        w.focus(&self.root);
        if restore_strip {
            self.focus_tab_strip(w);
        } else if let FormType::DeepRecords(Some(saved)) = &f.kind
            && let Some(parent) = &self.form
        {
            self.ax.restore_focus(parent.id, saved, w);
        } else if f.return_to_tool_search
            && self.form.is_none()
            && self.page == Page::Tools
            && let Some(filters) = &self.filters
        {
            filters
                .tools
                .update(cx, |field, cx| field.focus(w, cx, false));
        }
        if matches!(
            self.form.as_ref().map(|f| &f.kind),
            Some(FormType::Tool("recovery"))
        ) {
            self.refresh_recovery(w, cx);
        }
        if self.form.is_none() {
            if self.shell && self.jobs.is_empty() && !self.pending_shell() {
                if self.request_close(w, cx) {
                    w.remove_window();
                }
            } else {
                self.advance(w, cx);
            }
        }
        cx.notify();
    }
    fn done(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        while let Some(mut form) = self.form.take() {
            form.release_images(w);
            self.form = form.parent.map(|f| *f);
        }
        self.popup = None;
        self.focus_list(w, cx);
        // A handoff may already have been drained while this sheet was open.
        // Let the submit handler install any next sheet or listing first.
        // advance() checks closing, the current sheet and running listings.
        if !self.shell && (!self.pending.is_empty() || !self.launch_issues.is_empty()) {
            cx.defer_in(w, |v, w, cx| v.advance(w, cx));
        }
    }
    pub(super) fn fit_shell(&mut self, w: &Window, cx: &App) {
        let preferred = match &self.form {
            Some(form) => match form.kind {
                // Await the first list before choosing a height, then share
                // the same footprint while moving between related sheets.
                FormType::Vault if form.busy && form.lines.is_empty() => return,
                FormType::Vault
                | FormType::Password(_)
                | FormType::Tool("vault-add" | "vault-delete") => form.credential_bounds(),
                FormType::Message if form.fields.contains_key("password") => {
                    form.credential_bounds()
                }
                FormType::Message if !form.rows.is_empty() => {
                    (568, 204 + 54 * form.rows.len().min(6) as u16)
                }
                FormType::Message => (536, 320),
                FormType::ShellDefaults(_) => (548, 344),
                FormType::IncompleteGroup => (594, 326 + 46 * form.sources.len().min(5) as u16),
                FormType::Confirm(_) | FormType::Exit { .. }
                    if form.lines.len() == 1
                        && matches!(&form.lines[0].part, Part::Text(note) if note.chars().count()<=80) =>
                {
                    (540, 236)
                }
                FormType::Confirm(_)
                | FormType::Exit { .. }
                | FormType::ExitOutputs
                | FormType::ExitPaused(_) => (550, 382),
                FormType::Create => (632, 584),
                _ => (638, 514),
            },
            None if !self.jobs.is_empty() => (526, 258),
            _ => return,
        };
        if self.shell_size != preferred {
            fit_client(w, self.shell_size, preferred, cx);
            self.shell_size = preferred;
        }
    }
    pub(super) fn confirm_shell_defaults(
        &mut self,
        review: shell_queue::DefaultsReview,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use qing_zip::batch::limits::display_gib;

        // Replace the transient startup notice with a decision that stays
        // visible until the user either accepts this batch or cancels it.
        self.toast = None;
        let mut f = self.form(
            FormType::ShellDefaults(review),
            "无法读取原设置",
            "按默认设置继续",
        );
        f.cancel = "取消解压".into();
        if let Some(problem) = &self.settings_problem {
            f.warn(problem.clone());
        }
        f.text(format!(
            "本次将解压 {} 项，保留原包，不覆盖已有文件。",
            review.count
        ));
        if review.quick {
            let limits = &self.prefs.deep_limits;
            f.text(format!(
                "一键解压每项最多 {} 层、{} 个压缩包、{} 个文件，累计解码上限 {} GiB，预留 {} GiB 空间。",
                limits.depth, limits.archives, limits.files,
                display_gib(limits.bytes), display_gib(limits.reserve_bytes)
            ));
        }
        f.note("如需沿用原设置，请取消解压，关闭旧版并检查配置后重试。");
        self.show(f, w, cx);
    }
    /// A read-only view. Retrying from an earlier job would replace the
    /// current, possibly edited creation draft.
    pub(super) fn compression_receipts(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.shell {
            return;
        }
        let rows: Vec<_> = self
            .jobs
            .iter()
            .rev()
            .filter(|job| job.operation == "create" && !job.running())
            .map(|job| {
                if let Some(c) = job.creation.as_ref().filter(|c| c.group()) {
                    return (
                        format!("{}  ·  {}", job.status, c.summary()),
                        caption(&job.output),
                    );
                }
                let path = if job.output.is_empty() {
                    &job.path
                } else {
                    &job.output
                };
                (
                    format!("{}  ·  {}", job.status, caption(leaf(path))),
                    caption(path),
                )
            })
            .collect();
        if rows.is_empty() {
            return;
        }
        let mut f = self.form(FormType::Message, "最近的压缩结果", "");
        f.table_with(rows, RowText::Location);
        self.show(f, w, cx);
    }
    pub(super) fn review_partial(
        &mut self,
        group: instance::PartialCompression,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut f = self.form(
            FormType::IncompleteGroup,
            "部分来源不可用",
            "用可用项目新建",
        );
        f.warn(group.reason);
        f.section(format!("可用的 {} 项", group.inputs.len()));
        f.table(
            group
                .inputs
                .iter()
                .map(|s| (caption(leaf(s)), caption(s)))
                .collect(),
        );
        f.sources = group.inputs;
        f.note("只会将上面列出的项目带到新建压缩包窗口。取消后不创建文件。");
        self.show(f, w, cx);
    }
    pub(super) fn launch_problem(
        &mut self,
        reason: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.message("部分来源未能处理", reason, w, cx);
    }
    pub(super) fn startup_problem(
        &mut self,
        reason: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shell && instance::offer_empty_compression() {
            let mut f = self.form(FormType::IncompleteGroup, "选择的项目过多", "新建压缩包");
            f.warn(reason);
            f.note("新建窗口会从空列表开始，请重新选择要压缩的文件。");
            self.show(f, w, cx);
        } else {
            self.message("无法开始操作", reason, w, cx);
        }
    }
    fn message(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut f = self.form(FormType::Message, title, "");
        f.text(message);
        self.show(f, w, cx);
    }
    pub(super) fn writing(&self) -> bool {
        self.form.as_ref().is_some_and(|f| f.writing)
    }

    /// All destructive or durable dialog operations go through this path.
    /// Esc, re-submission, drops and WM_CLOSE are held off until the result
    /// reaches this exact sheet. Read-only previews remain interruptible.
    fn commit_dialog<T: Send + 'static>(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
        task: impl FnOnce() -> Result<T, String> + Send + 'static,
        finish: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(form) = self.form.as_mut().filter(|f| !f.busy) else {
            return;
        };
        form.writing = true;
        w.focus(&self.root);
        self.dialog_task(w, cx, task, finish);
    }

    fn dialog_task<T: Send + 'static>(
        &mut self,
        w: &Window,
        cx: &mut Context<Self>,
        task: impl FnOnce() -> Result<T, String> + Send + 'static,
        finish: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(f) = self.form.as_mut() else { return };
        if f.writing && f.busy {
            return;
        }
        f.generation += 1;
        let (id, generation) = (f.id, f.generation);
        f.busy = true;
        f.error.clear();
        cx.notify();
        let task = cx.background_executor().spawn(async move { task() });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |v, w, cx| {
                if v.closing {
                    return;
                }
                let visible = v.form.as_ref().is_some_and(|f| f.id == id);
                let Some(f) = v
                    .form
                    .as_mut()
                    .and_then(|f| f.find_mut(id))
                    .filter(|f| f.generation == generation)
                else {
                    return;
                };
                f.writing = false;
                f.busy = false;
                if !visible {
                    f.error = "面板已切换，请重新操作。".into();
                    cx.notify();
                    return;
                }
                match result {
                    Ok(value) => finish(v, value, w, cx),
                    Err(e) => v.error(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn begin_simple(&mut self, a: Action, w: &mut Window, cx: &mut Context<Self>) {
        let mut f = match a {
            Action::OpenPath => {
                let mut f = self.form(FormType::Path, "从路径打开", "打开");
                f.field("path", "文件", "", "粘贴压缩包路径", Some(Picker::File), cx);
                f.focus = Some("path");
                f
            }
            Action::Mask(on) => {
                // Reserve focus when this selection starts. A handoff received
                // during editing is newer and may activate after submission.
                self.pending.chosen();
                let mut f = self.form(
                    FormType::Mask(on),
                    if on {
                        "按名称选择"
                    } else {
                        "按名称取消选择"
                    },
                    "应用",
                );
                f.field("mask", "名称模式", "*.txt", "使用 * 和 ? 匹配", None, cx);
                f.focus = Some("mask");
                f
            }
            _ => self.form(FormType::ClearRecent, "清空最近打开的记录", "清空"),
        };
        if matches!(f.kind, FormType::ClearRecent) {
            f.text("仅清空此应用的历史记录，原文件仍会保留。");
        }
        self.show(f, w, cx);
    }
    pub(crate) fn submit(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let Some(f) = &self.form else { return Ok(()) };
        if f.busy
            || f.preview_state.hidden()
            || f.submit.is_empty()
            || f.invalid_destination(self.active_listing())
        {
            return Ok(());
        }
        match f.kind.clone() {
            FormType::Path => {
                let path = f.path("path", cx)?;
                self.done(w, cx);
                self.enqueue(vec![path], w, cx);
            }
            FormType::SourcePath => self.submit_source_path(w, cx)?,
            FormType::Volume => self.review_volumes(w, cx)?,
            FormType::ExitOutputs => {
                self.done(w, cx);
                // A new delivery, edit or paused session still needs its own review.
                if self.request_close(w, cx) {
                    w.remove_window();
                }
            }
            FormType::ExitPaused(reviewed) => {
                self.dismiss(w, cx);
                if self.close_after_review(&reviewed, w, cx) {
                    w.remove_window();
                }
            }
            FormType::Exit {
                accepted,
                receiving,
                jobs,
            } => {
                // A forwarded selection can arrive and be drained behind this
                // sheet. A count of zero at click time is not proof of consent.
                let new_local = !receiving && (self.picking_archives || self.pending.opening());
                if new_local
                    || self.deliveries.as_ref().is_some_and(|inbox| {
                        !accepted.is_some_and(|turn| inbox.close_reviewed(turn))
                    })
                {
                    self.done(w, cx);
                    self.confirm_exit(w, cx);
                    return Err(if self.shell {
                        "刚收到新的解压请求。请核对更新后的队列，再确认是否退出。".into()
                    } else {
                        "刚收到新的打开请求。再次确认将放弃打开这些文件，原文件保留。".into()
                    });
                }
                self.closing_jobs = jobs;
                self.cancel_exit(w, cx)
            }
            FormType::ShellDefaults(review) => {
                self.shell_queue.resolve_defaults(review, true);
                self.done(w, cx);
                self.advance(w, cx);
            }
            FormType::Mask(on) => {
                let mask = f.value("mask", cx);
                self.done(w, cx);
                self.continue_navigation(Nav::Mask(mask, on), cx);
            }
            FormType::ClearRecent => {
                self.store.clear_history(&mut self.prefs);
                self.dismiss(w, cx);
            }
            FormType::IncompleteGroup => {
                let inputs = std::mem::take(&mut self.form.as_mut().unwrap().sources);
                self.done(w, cx);
                self.show_create(inputs, w, cx);
            }
            FormType::Create => self.submit_create(w, cx)?,
            FormType::CreatePlan => {
                let tasks = std::mem::take(&mut self.form.as_mut().unwrap().tasks);
                self.create_tasks(tasks, w, cx);
            }
            FormType::Alias(i) => self.set_alias(i, w, cx)?,
            FormType::Extract => self.submit_extract(w, cx)?,
            FormType::Folders(_) => self.accept_folder(w, cx)?,
            FormType::Confirm(ticket) => {
                let (ticket, intent) = *ticket;
                if matches!(intent, Intent::Add { .. }) {
                    if f.destructive && !f.checked("approve-sync") {
                        return Err("请先核对并确认删除清单。".into());
                    }
                    self.launch_add(ticket, intent, w, cx);
                } else if matches!(
                    ticket.request.operation.as_str(),
                    "extract" | "deep-extract"
                ) {
                    self.commit_extraction(ticket, intent, w, cx);
                } else {
                    self.done(w, cx);
                    self.start(ticket, intent, w, cx);
                }
            }
            FormType::Password(id) => self.retry_password(id, w, cx)?,
            FormType::Job(id) => self.retry_job(id, w, cx)?,
            FormType::Maintenance(mode) => self.submit_maintenance(mode, w, cx)?,
            FormType::SaveCopy(source) => self.submit_save_as(*source, w, cx)?,
            FormType::Tool(tool) => self.submit_tool(tool, w, cx)?,
            FormType::Columns => self.submit_columns(w, cx)?,
            FormType::Vault => self.submit_vault(w, cx)?,
            FormType::Intake => self.accept_intake(w, cx)?,
            FormType::Preview => self.preview_selected(w, cx)?,
            FormType::Message | FormType::DeepRecords(_) => self.dismiss(w, cx),
        }
        Ok(())
    }
}
