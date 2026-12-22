//! NeoCal: type an expression or use the keypad.
//!
//!     cargo run -p neo-calculator
//!     cargo run -p neo-calculator -- --snapshot target/snapshots
//!
//! Understands `+ − × ÷ ^ % !`, brackets, `sqrt sin cos tan ln log abs`,
//! `π e ans` and implicit multiplication such as `2π`. The result updates
//! as you type; Enter keeps it in the history.

// Release builds on Windows open no console window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod expr;

use neo::frp::Behavior;
use neo::prelude::*;
use neo::{Inputs, Key, KeyEvent, Outputs, Reactive, Size};
use neo_desktop::control::Commands;
use neo_desktop::reactive::Shared;
use neo_desktop::{Desktop, DesktopMsg};
use serde_json::json;

const HISTORY_LIMIT: usize = 50;

#[derive(Clone, Debug)]
enum Msg {
    Input(String),
    Insert(&'static str),
    Backspace,
    Clear,
    Equals,
    Recall(usize),
    ClearHistory,
    Scientific(bool),
    /// The Settings entry and panel every Neo app has.
    Desktop(DesktopMsg),
}

/// What NeoCal can be asked to do by name: from a key in its settings
/// file, a hook, or `neo run calculator.…`.
fn commands() -> Commands<Msg> {
    Commands::new("neo-calculator", "calculator")
        .with("input", "TEXT", "Puts TEXT in the input, in place of what is there.", |a| Ok(Msg::Input(a.text(0)?)))
        .add("equals", "Works out the input and keeps it in the history.", || Msg::Equals)
        .add("clear", "Empties the input.", || Msg::Clear)
        .add("backspace", "Takes the last character off the input.", || Msg::Backspace)
        .with("recall", "N", "Puts the Nth expression of the history (1 is the latest) back in the input.", |a| Ok(Msg::Recall((a.number(0)? as usize).saturating_sub(1))))
        .add("history.clear", "Empties the history.", || Msg::ClearHistory)
        .with("scientific", "true|false", "Shows or hides the scientific keys.", |a| Ok(Msg::Scientific(a.flag(0)?)))
        .event("result", "expression, value", "An expression was worked out and kept in the history.")
        .desktop(Msg::Desktop)
}

/// What is typed and what has been worked out: a fold over what the keys
/// and the keypad send.
#[derive(Clone, Debug, Default, PartialEq)]
struct Calc {
    input: String,
    ans: f64,
    history: Vec<(String, f64)>,
    error: Option<String>,
}

impl Calc {
    fn preview(&self) -> Option<Result<f64, String>> {
        if self.input.trim().is_empty() {
            return None;
        }
        Some(expr::eval(&self.input, self.ans))
    }

    /// The last result, as the input shows it once worked out.
    fn shown(v: f64) -> String {
        expr::format(v).replace(',', "").replace('−', "-")
    }

    /// What the calculation is after `m`. Messages that are not about it
    /// leave it as it is.
    fn step(&self, m: &Msg) -> Calc {
        let mut c = self.clone();
        match m {
            Msg::Input(s) => {
                c.input = s.clone();
                c.error = None;
            }
            Msg::Insert(s) => {
                // Starting a fresh number after a result replaces it; an operator continues from it.
                let continues = s.starts_with(|ch: char| "+−×÷^%!)".contains(ch));
                if c.history.first().is_some_and(|(_, v)| c.input == Self::shown(*v)) && !continues {
                    c.input.clear();
                }
                c.input.push_str(s);
                c.error = None;
            }
            Msg::Backspace => {
                c.input.pop();
                c.error = None;
            }
            Msg::Clear => {
                c.input.clear();
                c.error = None;
            }
            Msg::Equals => match expr::eval(&c.input, c.ans) {
                Ok(v) => {
                    c.history.insert(0, (c.input.trim().to_string(), v));
                    c.history.truncate(HISTORY_LIMIT);
                    c.ans = v;
                    c.input = Self::shown(v);
                    c.error = None;
                }
                Err(e) if !c.input.trim().is_empty() => c.error = Some(e),
                Err(_) => {}
            },
            Msg::Recall(i) => {
                if let Some((e, _)) = c.history.get(*i) {
                    c.input = e.clone();
                    c.error = None;
                }
            }
            Msg::ClearHistory => c.history.clear(),
            Msg::Scientific(_) | Msg::Desktop(_) => return c,
        }
        c
    }
}

/// NeoCal, as it starts.
struct NeoCal {
    desktop: Desktop,
    calc: Calc,
    scientific: bool,
}

impl NeoCal {
    fn new() -> Self {
        Self { desktop: Desktop::load(), calc: Calc::default(), scientific: false }
    }
}

/// What a running NeoCal shows, for tests and snapshots to look at.
struct Running {
    calc: Behavior<Calc>,
    scientific: Behavior<bool>,
    shared: Shared<Msg>,
}

impl Reactive for NeoCal {
    type Message = Msg;
    type Handle = Running;

    fn build(self, io: Inputs<Msg>) -> (Outputs<Msg>, Running) {
        let shared = Shared::with(&io, self.desktop, commands(), io.ui.filter_map(|m| if let Msg::Desktop(d) = m { Some(d) } else { None }));
        let calc = io.ui.fold(self.calc, |c, m| c.step(&m));
        let scientific = io.ui.filter_map(|m| if let Msg::Scientific(s) = m { Some(s) } else { None }).hold(self.scientific);

        // A result worked out with Enter or =, for `neo watch` and hooks:
        // the calculation just before, worked out.
        let results = io.ui.filter(|m| matches!(m, Msg::Equals)).snapshot(&calc, |_, c| c.input.trim().to_owned()).snapshot(&calc, |e, c| (e, expr::eval(&c.input, c.ans)));
        let results = results.filter_map(|(e, v)| v.ok().map(|v| (e, v)));
        shared.emit(&results, "result", |(expression, value)| json!({ "expression": expression, "value": value }));

        let content = calc.zip(&scientific, |c, s| row().spacing(12.0).width(Length::Fill).height(Length::Fill).padding([0.0, 12.0, 12.0, 12.0]).push(c.main(s)).push(c.history_panel()).into());
        let mut out = Outputs::new(shared.with_settings(&content, "NeoCal Settings", Msg::Desktop));
        out.title = Behavior::constant("NeoCal".into());
        out.window = WindowSettings { size: Size::new(760.0, 560.0), min_size: Some(Size::new(380.0, 480.0)), app_id: Some("org.neo.Calculator".into()), ..Default::default() };
        out.on_key = shared.on_key(|k: &KeyEvent| match &k.key {
            Key::Enter => Some(Msg::Equals),
            Key::Escape => Some(Msg::Clear),
            Key::Character(c) if c == "=" && !k.modifiers.command() => Some(Msg::Equals),
            _ => None,
        });
        shared.dress(&mut out, &io, Msg::Desktop);
        (out, Running { calc, scientific, shared })
    }
}

impl Calc {
    fn main(&self, scientific: bool) -> Element<Msg> {
        let (result, tone) = match (self.preview(), &self.error) {
            (_, Some(e)) => (e.clone(), Tone::Bad),
            (None, _) => ("0".to_string(), Tone::Faint),
            (Some(Ok(v)), _) => (format!("= {}", expr::format(v)), Tone::Muted),
            (Some(Err(_)), _) => ("…".to_string(), Tone::Faint),
        };
        let display = container(
            column()
                .spacing(6.0)
                .width(Length::Fill)
                .push(text_input("Type an expression", self.input.clone()).on_input(Msg::Input).on_submit(Msg::Equals).autofocus(true))
                .push(text(result).mono().role(TextRole::Heading).tone(tone).align(Align::End).width(Length::Fill).no_wrap()),
        )
        .surface(Surface::Well)
        .padding(14.0)
        .width(Length::Fill);

        let basic: [[&'static str; 4]; 5] = [["C", "( )", "%", "÷"], ["7", "8", "9", "×"], ["4", "5", "6", "−"], ["1", "2", "3", "+"], ["0", ".", "⌫", "="]];
        let sci: [[&'static str; 3]; 5] = [["sin", "cos", "tan"], ["ln", "log", "√"], ["x²", "^", "!"], ["π", "e", "ans"], ["(", ")", "1/x"]];
        let key = |k: &'static str| -> Element<Msg> {
            let (msg, tone, accent) = match k {
                "C" => (Msg::Clear, Tone::Bad, false),
                "⌫" => (Msg::Backspace, Tone::Muted, false),
                "=" => (Msg::Equals, Tone::Inherit, true),
                "( )" => (Msg::Insert(if self.input.matches('(').count() > self.input.matches(')').count() { ")" } else { "(" }), Tone::Muted, false),
                "÷" | "×" | "−" | "+" | "%" | "^" | "!" => (Msg::Insert(k), Tone::Accent, false),
                "sin" | "cos" | "tan" | "ln" | "log" => (Msg::Insert(match k { "sin" => "sin(", "cos" => "cos(", "tan" => "tan(", "ln" => "ln(", _ => "log(" }), Tone::Muted, false),
                "√" => (Msg::Insert("√("), Tone::Muted, false),
                "x²" => (Msg::Insert("^2"), Tone::Muted, false),
                "1/x" => (Msg::Insert("^-1"), Tone::Muted, false),
                "π" | "e" | "ans" | "(" | ")" => (Msg::Insert(k), Tone::Muted, false),
                d => (Msg::Insert(d), Tone::Inherit, false),
            };
            let label = text(k).role(TextRole::Title).tone(tone);
            let mut b = Button::new(label).on_press(msg).width(Length::Fill).height(Length::Fill).padding(0.0);
            if accent {
                b = b.kind(ButtonKind::Accent);
            }
            b.into()
        };
        let mut pad = row().spacing(10.0).width(Length::Fill).height(Length::Fill);
        if scientific {
            let mut col = column().spacing(10.0).width(Length::Portion(3)).height(Length::Fill);
            for r in sci {
                col = col.push(r.iter().fold(row().spacing(10.0).width(Length::Fill).height(Length::Fill), |line, k| line.push(key(k))));
            }
            pad = pad.push(col);
        }
        let mut col = column().spacing(10.0).width(Length::Portion(4)).height(Length::Fill);
        for r in basic {
            col = col.push(r.iter().fold(row().spacing(10.0).width(Length::Fill).height(Length::Fill), |line, k| line.push(key(k))));
        }
        pad = pad.push(col);

        let mode = row().width(Length::Fill).align(Align::Center).push(segmented(["Basic", "Scientific"], Some(scientific as usize), |i| Msg::Scientific(i == 1))).push(Space::fill_x());
        container(column().spacing(14.0).width(Length::Fill).height(Length::Fill).push(mode).push(display).push(pad)).surface(Surface::Card).padding(16.0).width(Length::Fill).height(Length::Fill).into()
    }

    fn history_panel(&self) -> Element<Msg> {
        let mut list = column().spacing(2.0).width(Length::Fill);
        if self.history.is_empty() {
            list = list.push(container(text("Results you keep with Enter or = appear here. Click one to reuse it.").role(TextRole::Caption).tone(Tone::Muted)).padding([8.0, 6.0]));
        }
        for (i, (e, v)) in self.history.iter().enumerate() {
            let item = column().spacing(2.0).width(Length::Fill).push(text(e.clone()).mono().role(TextRole::Caption).tone(Tone::Muted).no_wrap()).push(text(expr::format(*v)).mono().role(TextRole::Strong).no_wrap());
            list = list.push(Button::new(item).kind(ButtonKind::Ghost).padding([10.0, 8.0]).width(Length::Fill).align_x(Align::Start).on_press(Msg::Recall(i)));
        }
        let header = row()
            .width(Length::Fill)
            .align(Align::Center)
            .padding([6.0, 4.0])
            .push(text("History").role(TextRole::Label).tone(Tone::Muted))
            .push(Space::fill_x())
            .push(icon_button(icons::TRASH_2, 30.0).kind(ButtonKind::Ghost).on_press_maybe((!self.history.is_empty()).then_some(Msg::ClearHistory)));
        column().spacing(4.0).width(220.0).height(Length::Fill).push(header).push(scrollable(list).height(Length::Fill)).into()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(i) = args.iter().position(|a| a == "--snapshot") {
        snapshots(std::path::PathBuf::from(args.get(i + 1).cloned().unwrap_or_else(|| "target/snapshots".into())));
        return;
    }
    if let Err(e) = neo::run_reactive(NeoCal::new()) {
        eprintln!("neo-calculator: {e}");
        std::process::exit(1);
    }
}

fn harness(app: NeoCal) -> neo::testing::ReactiveHarness<NeoCal> {
    neo::testing::reactive(app, Size::new(760.0, 560.0)).expect("GPU")
}

fn snapshots(dir: std::path::PathBuf) {
    std::fs::create_dir_all(&dir).expect("create snapshot dir");
    for (name, scheme, sci) in [("calculator-light", neo_desktop::SchemePref::Light, false), ("calculator-dark", neo_desktop::SchemePref::Dark, true)] {
        let mut desktop = Desktop::load();
        desktop.appearance.scheme = scheme;
        let mut calc = Calc::default();
        for e in ["1280 × 0.15", "2π × 3^2", "sqrt(2)"] {
            calc = calc.step(&Msg::Input(e.into())).step(&Msg::Equals);
        }
        calc.input = "ans × 100 + 12%".into();
        let mut h = harness(NeoCal { desktop, calc, scientific: sci });
        let path = dir.join(format!("{name}.png"));
        h.save_png(&path, 1.0).expect("write png");
        println!("wrote {}", path.display());
    }
    // The settings every app has, with a nightly waiting to be installed.
    use neo_desktop::update::{Channel, Release, Status};
    let mut desktop = Desktop::load();
    desktop.appearance.scheme = neo_desktop::SchemePref::Dark;
    desktop.settings_open = true;
    desktop.prefs.channel = Channel::Nightly;
    desktop.prefs.auto_update = false;
    desktop.update = Status::Available(Release { channel: Channel::Nightly, version: "0.1.0".into(), commit: "8e355241c0ffee".into(), date: "2026-12-16T03:12:00Z".into(), assets: vec![] });
    let mut h = harness(NeoCal { desktop, calc: Calc::default(), scientific: false });
    let path = dir.join("calculator-settings.png");
    h.save_png(&path, 1.0).expect("write png");
    println!("wrote {}", path.display());
}

#[cfg(test)]
mod tests {
    use super::*;
    use neo::Modifiers;

    #[test]
    fn typing_and_enter_keep_a_result() {
        let mut h = harness(NeoCal::new());
        let calc = |h: &neo::testing::ReactiveHarness<NeoCal>| h.app().handle().calc.sample();
        // The expression field has focus when the window opens.
        h.type_text("2+3×4");
        assert_eq!(calc(&h).input, "2+3×4");
        h.key(Key::Enter, Modifiers::default());
        assert_eq!(calc(&h).history[0].1, 14.0);
        assert_eq!(calc(&h).input, "14");
        // An operator continues from the result; a digit starts afresh.
        h.app_mut().send(Msg::Insert("×"));
        h.app_mut().send(Msg::Insert("2"));
        h.app_mut().send(Msg::Equals);
        assert_eq!(calc(&h).ans, 28.0);
        h.app_mut().send(Msg::Insert("5"));
        assert_eq!(calc(&h).input, "5");
    }

    #[test]
    fn the_keypad_mode_is_a_behavior_of_what_was_chosen() {
        let mut h = harness(NeoCal::new());
        assert!(!h.app().handle().scientific.sample());
        h.app_mut().send(Msg::Scientific(true));
        assert!(h.app().handle().scientific.sample());
        // Choosing the mode leaves the calculation alone.
        assert_eq!(h.app().handle().calc.sample(), Calc::default());
    }

    #[test]
    fn a_result_is_said_to_have_happened() {
        let mut h = harness(NeoCal::new());
        let control = h.app().handle().shared.control.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        control.with(|c| c.watch(tx));
        h.app_mut().send(Msg::Input("6×7".into()));
        h.app_mut().send(Msg::Equals);
        let said: Vec<_> = rx.try_iter().collect();
        assert!(said.iter().any(|e| e.to_string().contains("\"value\":42")), "{said:?}");
    }
}
