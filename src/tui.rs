//! The TUI: the thread tree and the attention list, drawn with
//! [ratatui](https://ratatui.rs/). See `docs/reference/book/10-interface/spec.md`.
//!
//! It has no powers of its own. Each key runs the same function as its
//! command in [`crate::cli`], with the same catch-up first and the same
//! refusals. A question that a command asks at the terminal, such as "Close
//! it?", appears here as a card, through [`crate::cli::confirm::Asker`].
//!
//! It keeps no state. It reads the database when it opens, after each
//! action, and when no key came for a second. Quitting stops nothing.
//!
//! The attention list is the one `kk status` prints
//! ([`crate::cli::attention`]). The approval card runs `kk approve` with
//! the tip it shows, so a yes covers only the work the person saw.

mod draw;
mod model;
mod theme;

use std::path::PathBuf;

use ratatui::Frame;
use serde_json::json;

use crate::cli::confirm::{self, Asker};
use crate::cli::{self, Output, Started, begin};
use crate::failure::Failure;
use crate::operations::Context;
use crate::outside::Outside;
use crate::outside::screen::{App, Flow, Key};
use crate::store::Store;
use model::Model;

/// `kk` at a terminal: opens the TUI and returns when the person quits.
///
/// With no registered repo it names `kk init` and quits, as the spec says,
/// without opening the screen.
pub(crate) fn open(outside: &Outside) -> Result<Output, Failure> {
    let Started { cx, store, cwd } = begin(outside)?;
    if Model::repos(&store, &cwd)?.is_empty() {
        return Ok(Output {
            json: json!({ "repos": [] }),
            text: "No repos yet. Run `kk init` in a jj repository.".to_string(),
        });
    }
    let model = Model::read(&cx, &store, &cwd, false)?;
    // From here on, text on standard error would break the screen.
    cli::hold_warnings();
    let mut tui = Tui {
        outside,
        cx,
        store,
        cwd,
        model,
        show_closed: false,
        focus: Focus::Tree,
        selected: None,
        attention_at: 0,
        tree_top: 0,
        overlay: Overlay::None,
        message: None,
        no_color: theme::no_color(),
    };
    tui.select_first_or_current();
    let result = outside.screen.run(&mut tui);
    let warnings = cli::held_warnings();
    drop(tui);
    // Warnings gathered in the last moments still reach the person.
    for warning in warnings {
        eprintln!("kk: {warning}");
    }
    result.map(|()| Output::nothing())
}

/// Which list the arrow keys move in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Tree,
    Attention,
}

/// A card or form on top of the screen. Keys go to it first.
enum Overlay {
    None,
    Help,
    /// The form for `n`, `N`, and `p`.
    Form(Form),
    /// The card for `a`: proposed work that waits for the owner's yes.
    Approve(Approval),
    /// The plan of a command that asks before it acts, such as `kk close`.
    Confirm {
        thread_id: String,
        title: String,
        plan: String,
        question: String,
        changed: bool,
        /// For the owner's own child: the plan if it is kept instead. The
        /// card then offers `f fold` and `k keep` in place of `y`.
        keep_plan: Option<String>,
    },
    /// The choices `kk inbox` lists for a thread.
    Repair {
        thread_id: String,
        title: String,
        plan: String,
        choices: Vec<String>,
    },
    /// `kk events <thread>`.
    Events {
        title: String,
        lines: Vec<String>,
    },
}

struct Form {
    kind: FormKind,
    name: String,
    prompt: String,
    /// 0 for the name, 1 for the prompt. The `p` form has only the prompt.
    field: usize,
    /// Why kiki refused, if it did. The text stays.
    error: Option<String>,
}

/// What a form's Enter runs, with the thread it acts on as `(id, name)`.
enum FormKind {
    /// `kk new --base trunk`, or with a thread, `kk new --base <thread>`.
    New(Option<(String, String)>),
    /// `kk prompt <thread> -m <text>`.
    Prompt(String, String),
}

/// The approval card and what the person is doing on it.
struct Approval {
    card: crate::thread::approve::Card,
    /// Why the last key changed nothing, such as a tip that changed while
    /// the person read the card. The card above it is the new one.
    refused: Option<String>,
    /// The reason being typed after `r`, or `None` before `r`.
    reason: Option<String>,
}

struct Tui<'a> {
    outside: &'a Outside,
    cx: Context<'a>,
    store: Store,
    cwd: PathBuf,
    model: Model,
    show_closed: bool,
    focus: Focus,
    /// The selected thread's id, so the selection stays on it as rows come
    /// and go.
    selected: Option<String>,
    attention_at: usize,
    /// The first tree line on screen, when the tree scrolls.
    tree_top: usize,
    overlay: Overlay,
    /// What the last action said.
    message: Option<String>,
    no_color: bool,
}

impl App for Tui<'_> {
    fn draw(&mut self, frame: &mut Frame<'_>) {
        draw::draw(self, frame);
    }

    fn key(&mut self, key: Key) -> Flow {
        if key == Key::Interrupt {
            return Flow::Quit;
        }
        match &mut self.overlay {
            Overlay::None => self.key_on_screen(key),
            Overlay::Form(_) => {
                self.key_in_form(key);
                Flow::Stay
            }
            Overlay::Approve(_) => {
                self.key_on_approval(key);
                Flow::Stay
            }
            _ => {
                self.key_on_card(key);
                Flow::Stay
            }
        }
    }

    fn refresh(&mut self) {
        self.reread();
    }
}

impl Tui<'_> {
    /// Every thread row on screen, in order, as `(repo, row)`.
    fn rows(&self) -> Vec<(usize, usize)> {
        self.model
            .repos
            .iter()
            .enumerate()
            .flat_map(|(repo, shown)| (0..shown.rows.len()).map(move |row| (repo, row)))
            .collect()
    }

    fn row(&self, at: (usize, usize)) -> &model::RowModel {
        &self.model.repos[at.0].rows[at.1]
    }

    /// Where the selected row is in [`Tui::rows`].
    fn selected_index(&self) -> Option<usize> {
        let rows = self.rows();
        let id = self.selected.as_deref()?;
        rows.iter().position(|&at| self.row(at).thread_id == id)
    }

    fn attention(&self) -> Vec<&model::AttentionModel> {
        self.model
            .repos
            .iter()
            .flat_map(|repo| repo.attention.iter())
            .collect()
    }

    fn select_first_or_current(&mut self) {
        let rows = self.rows();
        let current = rows.iter().find(|&&at| self.row(at).current);
        self.selected = current
            .or(rows.first())
            .map(|&at| self.row(at).thread_id.clone());
    }

    /// The thread the keys act on: the selected row, or the selected line
    /// of the attention list. Returns its id and name.
    fn target(&self) -> Option<(String, String)> {
        match self.focus {
            Focus::Tree => {
                let at = self.rows()[self.selected_index()?];
                let row = self.row(at);
                Some((row.thread_id.clone(), row.name.clone()))
            }
            Focus::Attention => {
                let line = self.attention().get(self.attention_at).copied()?;
                if line.thread_id.is_empty() {
                    return None;
                }
                Some((line.thread_id.clone(), line.thread.clone()))
            }
        }
    }

    /// Reads the database again, keeping the selection on the same thread.
    fn reread(&mut self) {
        match Model::read(&self.cx, &self.store, &self.cwd, self.show_closed) {
            Ok(model) => self.model = model,
            Err(failure) => self.message = Some(format!("kk: {}", failure.message)),
        }
        if self.selected_index().is_none() {
            self.select_first_or_current();
        }
        let count = self.attention().len();
        if count == 0 {
            self.focus = Focus::Tree;
            self.attention_at = 0;
        } else {
            self.attention_at = self.attention_at.min(count - 1);
        }
    }

    /// Shows what a command printed, or why it refused, then reads again.
    ///
    /// It catches up first. A command saves what jj looked like before it
    /// acted, so without a new look the tree would show jj from before the
    /// action, such as a bookmark that kiki itself just moved.
    fn finish(&mut self, result: Result<Output, Failure>) {
        let mut said = match result {
            Ok(output) => output.text,
            Err(failure) => failure_text(&failure),
        };
        let scope = crate::catchup::Scope::Command {
            cwd: self.cwd.clone(),
        };
        match crate::catchup::catch_up(&self.cx, &mut self.store, &scope) {
            Ok(report) => cli::warn(&report.warnings),
            Err(failure) => said.push_str(&format!("\n{}", failure_text(&failure))),
        }
        for warning in cli::held_warnings() {
            said.push_str(&format!("\nkk: {warning}"));
        }
        self.message = (!said.trim().is_empty()).then_some(said);
        self.reread();
    }

    fn key_on_screen(&mut self, key: Key) -> Flow {
        self.message = None;
        match key {
            Key::Char('q') => return Flow::Quit,
            Key::Up | Key::Char('k') => self.step(-1),
            Key::Down | Key::Char('j') => self.step(1),
            Key::Tab | Key::BackTab => {
                self.focus = match self.focus {
                    Focus::Tree if !self.attention().is_empty() => Focus::Attention,
                    _ => Focus::Tree,
                };
            }
            Key::Char('?') => self.overlay = Overlay::Help,
            Key::Char('z') => {
                self.show_closed = !self.show_closed;
                self.reread();
            }
            Key::Char('n') => self.open_form(FormKind::New(None)),
            Key::Char('N') => {
                if let Some(target) = self.target() {
                    self.open_form(FormKind::New(Some(target)));
                }
            }
            Key::Char('p') => {
                if let Some((id, name)) = self.target() {
                    self.open_form(FormKind::Prompt(id, name));
                }
            }
            Key::Char('a') => {
                if let Some((id, _)) = self.target() {
                    self.open_approval(&id, None);
                }
            }
            Key::Enter => {
                if let Some((id, _)) = self.target() {
                    let result = cli::switch::switch(self.outside, Some(&id));
                    self.finish(result);
                }
            }
            Key::Char('x') => {
                if let Some((id, name)) = self.target() {
                    self.close(&id, &name, None);
                }
            }
            Key::Char('o') => {
                if let Some((id, _)) = self.target() {
                    let result = cli::lifecycle::resume(
                        self.outside,
                        std::slice::from_ref(&id),
                        false,
                        None,
                        false,
                    );
                    self.finish(result);
                }
            }
            Key::Char('s') => {
                if let Some((id, _)) = self.target() {
                    let result = cli::lifecycle::resume(
                        self.outside,
                        std::slice::from_ref(&id),
                        false,
                        None,
                        false,
                    );
                    self.finish(result);
                }
            }
            Key::Char('f') => {
                if let Some((id, name)) = self.target() {
                    self.repair(&id, &name, None);
                }
            }
            Key::Char('e') => {
                if let Some((id, name)) = self.target() {
                    match cli::events::thread_lines(self.outside, &id) {
                        Ok(lines) => {
                            self.overlay = Overlay::Events {
                                title: format!("events of {name}"),
                                lines,
                            }
                        }
                        Err(failure) => self.finish(Err(failure)),
                    }
                }
            }
            _ => {}
        }
        Flow::Stay
    }

    fn step(&mut self, by: isize) {
        match self.focus {
            Focus::Tree => {
                let rows = self.rows();
                if rows.is_empty() {
                    return;
                }
                let at = self.selected_index().unwrap_or(0) as isize + by;
                let at = at.clamp(0, rows.len() as isize - 1) as usize;
                self.selected = Some(self.row(rows[at]).thread_id.clone());
            }
            Focus::Attention => {
                let count = self.attention().len() as isize;
                if count > 0 {
                    self.attention_at =
                        (self.attention_at as isize + by).clamp(0, count - 1) as usize;
                }
            }
        }
    }

    fn open_form(&mut self, kind: FormKind) {
        let field = match kind {
            FormKind::New(_) => 0,
            FormKind::Prompt(..) => 1,
        };
        self.overlay = Overlay::Form(Form {
            kind,
            name: String::new(),
            prompt: String::new(),
            field,
            error: None,
        });
    }

    fn key_in_form(&mut self, key: Key) {
        let Overlay::Form(form) = &mut self.overlay else {
            return;
        };
        let field = if form.field == 0 {
            &mut form.name
        } else {
            &mut form.prompt
        };
        match key {
            Key::Esc => self.overlay = Overlay::None,
            Key::Tab | Key::BackTab | Key::Up | Key::Down => {
                if matches!(form.kind, FormKind::New(_)) {
                    form.field = 1 - form.field;
                }
            }
            Key::Backspace => {
                field.pop();
            }
            Key::Char(typed) => field.push(typed),
            Key::Enter => {
                let filled = |text: &str| {
                    let text = text.trim();
                    (!text.is_empty()).then(|| text.to_string())
                };
                let base = match &form.kind {
                    FormKind::New(base) => base,
                    FormKind::Prompt(id, _) => {
                        // `p` is `kk prompt <thread> -m <text>`.
                        match cli::wait::prompt(
                            self.outside,
                            std::slice::from_ref(id),
                            &form.prompt,
                        ) {
                            Ok(output) => {
                                self.overlay = Overlay::None;
                                self.finish(Ok(output));
                            }
                            Err(failure) => {
                                form.error = Some(failure_text(&failure));
                                let _ = cli::held_warnings();
                                self.reread();
                            }
                        }
                        return;
                    }
                };
                // `n` is `kk new --base trunk`; `N` is `kk new --base <thread>`.
                let request = crate::thread::create::Request {
                    name: filled(&form.name),
                    prompt: filled(&form.prompt),
                    base: Some(
                        base.as_ref()
                            .map_or("trunk".to_string(), |(id, _)| id.clone()),
                    ),
                    ..Default::default()
                };
                match cli::threads::new(self.outside, &request) {
                    Ok(output) => {
                        self.overlay = Overlay::None;
                        let made = output.json["thread_id"].as_str().map(str::to_string);
                        self.focus = Focus::Tree;
                        self.finish(Ok(output));
                        if made.is_some() {
                            self.selected = made;
                        }
                    }
                    Err(failure) => {
                        // The form stays open with the reason and the text.
                        form.error = Some(failure_text(&failure));
                        let _ = cli::held_warnings();
                        self.reread();
                    }
                }
            }
            _ => {}
        }
    }

    fn key_on_card(&mut self, key: Key) {
        let overlay = std::mem::replace(&mut self.overlay, Overlay::None);
        match overlay {
            Overlay::Confirm {
                thread_id,
                title,
                plan,
                question,
                changed,
                keep_plan,
            } => match (key, &keep_plan) {
                (Key::Char('y'), None) | (Key::Char('f'), Some(_)) => {
                    self.close(&thread_id, &title, Some(Agreed::First(plan)))
                }
                (Key::Char('k'), Some(keep)) => {
                    let keep = keep.clone();
                    self.close(&thread_id, &title, Some(Agreed::Keep(keep)))
                }
                (Key::Esc | Key::Char('n') | Key::Char('q'), _) => {}
                _ => {
                    self.overlay = Overlay::Confirm {
                        thread_id,
                        title,
                        plan,
                        question,
                        changed,
                        keep_plan,
                    }
                }
            },
            Overlay::Repair {
                thread_id,
                title,
                plan,
                choices,
            } => {
                let picked = match key {
                    Key::Char(digit @ '1'..='9') => {
                        choices.get(digit as usize - '1' as usize).cloned()
                    }
                    _ => None,
                };
                match (picked, key) {
                    (Some(choice), _) => self.repair(&thread_id, &title, Some(&choice)),
                    (None, Key::Esc | Key::Char('q')) => {}
                    (None, _) => {
                        self.overlay = Overlay::Repair {
                            thread_id,
                            title,
                            plan,
                            choices,
                        }
                    }
                }
            }
            // Help and events close on any key.
            _ => {}
        }
    }

    /// `a`: reads the approval card for the thread, after a catch-up. If
    /// nothing waits for the owner, it says why, as `kk approve` would.
    /// `refused` says why the last key on a card changed nothing.
    fn open_approval(&mut self, thread_id: &str, refused: Option<String>) {
        match cli::lifecycle::approval_card(self.outside, thread_id) {
            Ok(card) => {
                let _ = cli::held_warnings();
                self.overlay = Overlay::Approve(Approval {
                    card,
                    refused,
                    reason: None,
                });
                self.reread();
            }
            Err(failure) => {
                self.finish(Err(failure));
                if let Some(refused) = refused {
                    let said = self.message.take().unwrap_or_default();
                    self.message = Some(format!("kk: {refused}\n{said}"));
                }
            }
        }
    }

    /// Keys on the approval card: `a` approves, `r` starts a reason and
    /// Enter rejects with it, and `esc` leaves the work waiting.
    fn key_on_approval(&mut self, key: Key) {
        let Overlay::Approve(approval) = &mut self.overlay else {
            return;
        };
        if let Some(reason) = &mut approval.reason {
            match key {
                Key::Esc => approval.reason = None,
                Key::Backspace => {
                    reason.pop();
                }
                Key::Char(typed) => reason.push(typed),
                Key::Enter if reason.trim().is_empty() => {
                    approval.refused = Some("type a reason first".to_string());
                }
                Key::Enter => {
                    let reason = reason.trim().to_string();
                    self.decide(Some(reason));
                }
                _ => {}
            }
            return;
        }
        match key {
            Key::Esc | Key::Char('q') => self.overlay = Overlay::None,
            // With `pr`, the decision is made on GitHub, so there is no `a`.
            Key::Char('a') if approval.card.approval != "pr" => self.decide(None),
            Key::Char('r') => {
                approval.reason = Some(String::new());
                approval.refused = None;
            }
            _ => {}
        }
    }

    /// Runs `kk approve` for the tip on the card, or with `reject`,
    /// `kk approve --reject -m <reason>`. If the tip changed, kiki
    /// refuses and changes nothing, and the card is drawn again.
    fn decide(&mut self, reject: Option<String>) {
        let Overlay::Approve(approval) = std::mem::replace(&mut self.overlay, Overlay::None) else {
            return;
        };
        let card = &approval.card;
        let result =
            cli::lifecycle::approve(self.outside, &card.thread_id, reject, Some(&card.tip));
        match result {
            Err(failure) if failure.reason == "tip_changed" => {
                let _ = cli::held_warnings();
                self.open_approval(&card.thread_id, Some(failure.message));
            }
            result => self.finish(result),
        }
    }

    /// `x`: runs `kk close`. Its question, if it asks one, becomes a card.
    /// After `y`, the plan is built again; if it changed, nothing is done
    /// and the new plan is shown.
    ///
    /// For the owner's own child, `kk close` asks "fold it?" and then "keep
    /// it instead?". The card shows both plans, and `k` answers no to the
    /// first and yes to the second (`10-interface/spec.md`).
    fn close(&mut self, thread_id: &str, name: &str, agreed: Option<Agreed>) {
        let mut card = Card::new(None);
        match &agreed {
            Some(Agreed::First(plan)) => card.agreed = Some(plan.clone()),
            Some(Agreed::Keep(plan)) => {
                card.agreed = Some(plan.clone());
                card.not_fold = true;
            }
            None => {}
        }
        let request = crate::thread::close::Request {
            thread: Some(thread_id.to_string()),
            ..Default::default()
        };
        let result = cli::lifecycle::close(self.outside, &mut card, &request);
        if result.is_err()
            && let Some((plan, question, flag)) = card.asked.first().cloned()
        {
            let _ = cli::held_warnings();
            let keep_plan = (flag.as_deref() == Some(crate::thread::close::FOLD_OR_KEEP))
                .then(|| card.asked.get(1).map(|(plan, _, _)| plan.clone()))
                .flatten();
            self.overlay = Overlay::Confirm {
                thread_id: thread_id.to_string(),
                title: name.to_string(),
                plan,
                question,
                changed: agreed.is_some(),
                keep_plan,
            };
            self.reread();
            return;
        }
        self.finish(result);
    }

    /// `f`: lists `kk inbox`'s choices for the thread on a card, or takes
    /// the one picked.
    fn repair(&mut self, thread_id: &str, name: &str, choice: Option<&str>) {
        let mut card = Card::new(None);
        let result = cli::lifecycle::inbox(
            self.outside,
            &mut card,
            false,
            Some(thread_id),
            choice,
            None,
        );
        if result.is_err()
            && let Some((plan, choices)) = card.choices
        {
            let _ = cli::held_warnings();
            self.overlay = Overlay::Repair {
                thread_id: thread_id.to_string(),
                title: name.to_string(),
                plan,
                choices,
            };
            return;
        }
        self.finish(result);
    }
}

/// Answers a command's question with a card instead of the terminal.
///
/// The first time, it notes the question and answers no, so the command
/// changes nothing and the TUI can show the card. After the person says
/// yes, it answers yes only if the plan is still the one they read.
struct Card {
    agreed: Option<String>,
    /// `k` on a fold-or-keep card: answer no to the fold question.
    not_fold: bool,
    /// Each question asked, in order: `(plan, question, flag)`.
    asked: Vec<(String, String, Option<String>)>,
    choices: Option<(String, Vec<String>)>,
}

/// Which answer the person gave on a close card, with the plan they read.
enum Agreed {
    /// `y`, or `f` on a fold-or-keep card: yes to the first question.
    First(String),
    /// `k`: no to folding, and yes to keeping.
    Keep(String),
}

impl Card {
    fn new(agreed: Option<String>) -> Card {
        Card {
            agreed,
            not_fold: false,
            asked: Vec::new(),
            choices: None,
        }
    }
}

impl Asker for Card {
    fn ask(&mut self, plan: &str, question: &str, flag: Option<&str>) -> Result<bool, Failure> {
        if self.not_fold && flag == Some(crate::thread::close::FOLD_OR_KEEP) {
            return Ok(false);
        }
        if self.agreed.as_deref() == Some(plan) {
            return Ok(true);
        }
        // A command may ask a second question after a no, as `kk close`
        // asks "keep it instead?" after "fold it?". The card shows the
        // first; for a fold-or-keep question it also shows the second.
        // `n` on a card cancels the command.
        self.asked.push((
            plan.to_string(),
            question.to_string(),
            flag.map(str::to_string),
        ));
        match self.agreed {
            Some(_) => Err(confirm::plan_changed(plan)),
            None => Ok(false),
        }
    }

    fn choose(&mut self, plan: &str, choices: &[&str]) -> Result<Option<String>, Failure> {
        self.choices = Some((
            plan.to_string(),
            choices.iter().map(|choice| choice.to_string()).collect(),
        ));
        Ok(None)
    }
}

/// A refusal as a command prints it on standard error.
fn failure_text(failure: &Failure) -> String {
    let mut text = format!("kk: {}", failure.message);
    for next in &failure.next {
        text.push_str(&format!("\n  try: {next}"));
    }
    text
}
