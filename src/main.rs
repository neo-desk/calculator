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
use neo_desktop::control::{Commands, Effect, Reply};
use neo_desktop::reactive::Shared;
use neo_desktop::{Desktop, DesktopMsg};
use serde_json::json;

const HISTORY_LIMIT: usize = 50;
/// The window's size before it has said what it is.
const START: Size = Size::new(760.0, 560.0);
/// Narrower than this, the history is left out: in a small tile, say.
const HISTORY_BELOW: f32 = 600.0;
/// Below this, in width or height, the keys are closer together.
const SMALL: Size = Size::new(440.0, 460.0);
/// Shorter than this, Basic and Scientific are not offered: there is room only for the keys.
const MODES_BELOW: f32 = 380.0;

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
    /// `calculator.evaluate`: an expression worked out as the input would
    /// be, without touching it, answered through the reply.
    Evaluate(String, Reply),
    /// `calculator.current`: the input, its value and the history.
    Current(Reply),
    /// The Settings entry and panel every Neo app has.
    Desktop(DesktopMsg),
}

/// What NeoCal can be asked to do by name: from a key in its settings
/// file, a hook, or `neo run calculator.…`.
fn commands() -> Commands<Msg> {
    Commands::new("neo-calculator", "calculator")
        .with("input", "text: text", "Puts TEXT in the input, in place of what is there.", |a| Ok(Msg::Input(a.text(0)?)))
        .effect(Effect::Change)
        .add("equals", "Works out the input and keeps it in the history.", || Msg::Equals)
        .effect(Effect::Change)
        .add("clear", "Empties the input.", || Msg::Clear)
        .effect(Effect::Change)
        .add("backspace", "Takes the last character off the input.", || Msg::Backspace)
        .effect(Effect::Change)
        .with("recall", "n: integer", "Puts the Nth expression of the history (1 is the latest) back in the input.", |a| Ok(Msg::Recall((a.number(0)? as usize).saturating_sub(1))))
        .effect(Effect::Change)
        // The history is not kept anywhere else, so emptying it can't be undone.
        .add("history.clear", "Empties the history.", || Msg::ClearHistory)
        .effect(Effect::Outward)
        .with("scientific", "on: bool", "Shows or hides the scientific keys.", |a| Ok(Msg::Scientific(a.flag(0)?)))
        .effect(Effect::Change)
        .query("evaluate", "expression: text", "number", "Works out EXPRESSION as the input would be, with `ans` the last result, leaving the input and the history as they are.", |a, reply| Ok(Msg::Evaluate(a.text(0)?, reply)))
        .effect(Effect::Read)
        .query("current", "", "{input: text, value?: number, history: list {expression: text, value: number}}", "What is in the input, its value if it can be worked out, and the history, the latest first.", |_, reply| Ok(Msg::Current(reply)))
        .effect(Effect::Read)
        .event("result", "expression: text, value: number", "An expression was worked out and kept in the history.")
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
            Msg::Scientific(_) | Msg::Evaluate(..) | Msg::Current(_) | Msg::Desktop(_) => return c,
        }
        c
    }
}

/// NeoCal, as it starts.
struct NeoCal {
    desktop: Desktop,
    calc: Calc,
    scientific: bool,
    /// How big the window is, until it says.
    size: Size,
}

impl NeoCal {
    fn new() -> Self {
        Self { desktop: Desktop::load(), calc: Calc::default(), scientific: false, size: START }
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

        // Queries, answered with the calculation as it stands.
        let evaluate = io.ui.filter_map(|m| if let Msg::Evaluate(e, r) = m { Some((e, r)) } else { None });
        evaluate
            .snapshot(&calc, |(e, r), c| (e, r, c.ans))
            .listen(|(e, reply, ans)| match expr::eval(&e, ans) {
                Ok(v) if v.is_finite() => reply.send(v),
                Ok(_) => reply.fail(format!("“{e}” is infinite")),
                Err(why) => reply.fail(format!("“{e}” can't be worked out: {why}")),
            })
            .forever();
        let current = io.ui.filter_map(|m| if let Msg::Current(r) = m { Some(r) } else { None });
        shared.answer(&current, &calc, |c| {
            let history: Vec<_> = c.history.iter().map(|(e, v)| json!({ "expression": e, "value": v })).collect();
            match c.preview() {
                Some(Ok(v)) if v.is_finite() => json!({ "input": c.input, "value": v, "history": history }),
                _ => json!({ "input": c.input, "history": history }),
            }
        });

        let room = io.geometry.map(|g| Room::of(g.frame.size())).hold(Room::of(self.size));

        let content = calc.zip(&scientific, |c, s| (c, s)).zip(&room, |(c, s), room| {
            let edge = if room.small { 8.0 } else { 12.0 };
            let r = row().spacing(12.0).width(Length::Fill).height(Length::Fill).padding([0.0, edge, edge, edge]).push(c.main(s, room));
            if room.history { r.push(c.history_panel()).into() } else { r.into() }
        });
        let mut out = Outputs::new(shared.with_settings(&content, "NeoCal Settings", Msg::Desktop));
        out.title = Behavior::constant("NeoCal".into());
        out.window = WindowSettings { size: START, min_size: Some(Size::new(220.0, 280.0)), app_id: Some("org.neo.Calculator".into()), ..Default::default() };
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

/// What a window has room for: a small tile beside others shows less.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Room {
    history: bool,
    /// The choice of Basic or Scientific.
    modes: bool,
    /// Small enough that everything stands closer together.
    small: bool,
}

impl Room {
    fn of(size: Size) -> Self {
        Room { history: size.w >= HISTORY_BELOW, modes: size.h >= MODES_BELOW, small: size.w < SMALL.w || size.h < SMALL.h }
    }
}

impl Calc {
    fn main(&self, scientific: bool, room: Room) -> Element<Msg> {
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
        .padding(if room.small { 10.0 } else { 14.0 })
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
        let gap = if room.small { 6.0 } else { 10.0 };
        let mut pad = row().spacing(gap).width(Length::Fill).height(Length::Fill);
        if scientific {
            let mut col = column().spacing(gap).width(Length::Portion(3)).height(Length::Fill);
            for r in sci {
                col = col.push(r.iter().fold(row().spacing(gap).width(Length::Fill).height(Length::Fill), |line, k| line.push(key(k))));
            }
            pad = pad.push(col);
        }
        let mut col = column().spacing(gap).width(Length::Portion(4)).height(Length::Fill);
        for r in basic {
            col = col.push(r.iter().fold(row().spacing(gap).width(Length::Fill).height(Length::Fill), |line, k| line.push(key(k))));
        }
        pad = pad.push(col);

        let mut page = column().spacing(if room.small { 8.0 } else { 14.0 }).width(Length::Fill).height(Length::Fill);
        if room.modes {
            page = page.push(row().width(Length::Fill).align(Align::Center).push(segmented(["Basic", "Scientific"], Some(scientific as usize), |i| Msg::Scientific(i == 1))).push(Space::fill_x()));
        }
        container(page.push(display).push(pad)).surface(Surface::Card).padding(if room.small { 10.0 } else { 16.0 }).width(Length::Fill).height(Length::Fill).into()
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
    let size = app.size;
    neo::testing::reactive(app, size).expect("GPU")
}

fn snapshots(dir: std::path::PathBuf) {
    std::fs::create_dir_all(&dir).expect("create snapshot dir");
    use neo_desktop::SchemePref::{Dark, Light};
    // The last two as they are in small tiles beside other windows.
    for (name, scheme, sci, size) in [("calculator-light", Light, false, START), ("calculator-dark", Dark, true, START), ("calculator-tile", Light, false, Size::new(300.0, 420.0)), ("calculator-tile-short", Dark, true, Size::new(460.0, 320.0))] {
        let mut desktop = Desktop::load();
        desktop.appearance.scheme = scheme;
        let mut calc = Calc::default();
        for e in ["1280 × 0.15", "2π × 3^2", "sqrt(2)"] {
            calc = calc.step(&Msg::Input(e.into())).step(&Msg::Equals);
        }
        calc.input = "ans × 100 + 12%".into();
        let mut h = harness(NeoCal { desktop, calc, scientific: sci, size });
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
    let mut h = harness(NeoCal { desktop, calc: Calc::default(), scientific: false, size: START });
    let path = dir.join("calculator-settings.png");
    h.save_png(&path, 1.0).expect("write png");
    println!("wrote {}", path.display());
}

#[cfg(test)]
mod tests {
    use super::*;
    use neo::Modifiers;

    /// NeoToolbox's Restart button runs this. Nothing holds it: NeoCal has
    /// no work under way, and its history lasts only while it runs.
    #[test]
    fn can_be_restarted_from_neo_toolbox() {
        assert!(commands().commands().any(|c| c.name == "calculator.updates.restart"));
    }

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

    #[test]
    fn a_typed_command_refuses_a_bad_argument() {
        use neo_desktop::control::Invocation;
        let run = |name: &str, args: Vec<serde_json::Value>| commands().resolve(&Invocation { name: name.into(), args });
        let e = run("calculator.recall", vec![json!("latest")]).unwrap_err();
        assert!(e.contains("whole number") && e.contains("(n)"), "{e}");
        let e = run("calculator.scientific", vec![json!("maybe")]).unwrap_err();
        assert!(e.contains("true or false"), "{e}");
        assert!(run("calculator.input", vec![]).unwrap_err().contains("needs text"));
        // Good arguments, as the command line gives them, still run.
        assert!(matches!(run("calculator.recall", vec![json!("2")]), Ok(Msg::Recall(1))));
        assert!(matches!(run("calculator.scientific", vec![json!("on")]), Ok(Msg::Scientific(true))));
    }

    #[test]
    fn every_command_says_what_it_does_and_takes_typed_arguments() {
        for c in commands().commands() {
            assert!(c.effect.is_some(), "{} has no effect", c.name);
            assert!(c.params.is_some(), "{} is untyped", c.name);
        }
    }

    /// Runs `name` as `neo run` does and waits for its answer.
    fn ask(h: &mut neo::testing::ReactiveHarness<NeoCal>, name: &str, args: Vec<serde_json::Value>) -> Result<serde_json::Value, String> {
        use neo_desktop::control::Invocation;
        let (m, answer) = h.app().handle().shared.control.with(|c| c.commands().resolve_asking(&Invocation { name: name.into(), args }))?;
        h.app_mut().send(m);
        answer.expect("a query").wait()
    }

    #[test]
    fn evaluate_answers_with_the_value_and_leaves_the_input_alone() {
        let mut h = harness(NeoCal::new());
        h.app_mut().send(Msg::Input("6×7".into()));
        h.app_mut().send(Msg::Equals);
        h.app_mut().send(Msg::Input("1+".into()));
        // `ans` is the last result, as it is when typed.
        assert_eq!(ask(&mut h, "calculator.evaluate", vec![json!("ans + 2^3")]), Ok(json!(50.0)));
        assert!(ask(&mut h, "calculator.evaluate", vec![json!("2 +")]).is_err());
        assert!(ask(&mut h, "calculator.evaluate", vec![json!("1/0")]).unwrap_err().contains("infinite"));
        let c = h.app().handle().calc.sample();
        assert_eq!((c.input.as_str(), c.history.len()), ("1+", 1));
    }

    #[test]
    fn current_answers_with_the_input_its_value_and_the_history() {
        let mut h = harness(NeoCal::new());
        h.app_mut().send(Msg::Input("2+3".into()));
        h.app_mut().send(Msg::Equals);
        h.app_mut().send(Msg::Input("5×4".into()));
        let got = ask(&mut h, "calculator.current", vec![]).unwrap();
        assert_eq!(got, json!({ "input": "5×4", "value": 20.0, "history": [{ "expression": "2+3", "value": 5.0 }] }));
        // Half typed, there is no value yet.
        h.app_mut().send(Msg::Input("5×".into()));
        assert_eq!(ask(&mut h, "calculator.current", vec![]).unwrap().get("value"), None);
    }

    /// Tells the app its window is `size`, as the window does, and draws it so.
    fn resize(h: &mut neo::testing::ReactiveHarness<NeoCal>, size: Size) {
        use armature::App as _;
        let frame = neo::Rect::new(0.0, 0.0, size.w, size.h);
        let _ = h.app().on_window_geometry(neo::WindowGeometry { frame, screen: frame, scale: 1.0 });
        h.resize(size);
        h.render(1.0);
    }

    #[test]
    fn a_small_tile_keeps_the_keys_and_leaves_the_history_out() {
        let mut h = harness(NeoCal::new());
        h.render(1.0);
        for size in [Size::new(260.0, 320.0), Size::new(220.0, 280.0), Size::new(460.0, 320.0)] {
            resize(&mut h, size);
            h.app_mut().send(Msg::Input("2+2".into()));
            h.app_mut().send(Msg::ClearHistory);
            h.render(1.0);
            // The last key, at the bottom right, is =: no history stands there.
            h.click(neo::Point::new(size.w - 30.0, size.h - 30.0));
            assert_eq!(h.app().handle().calc.sample().history.first().map(|(_, v)| *v), Some(4.0), "{size:?}");
        }
        // Back in a big window the history is there: its latest is clicked.
        resize(&mut h, START);
        h.app_mut().send(Msg::Input("7".into()));
        h.render(1.0);
        h.click(neo::Point::new(START.w - 120.0, 120.0));
        assert_eq!(h.app().handle().calc.sample().input, "2+2");
    }

    #[test]
    fn what_there_is_room_for_goes_by_the_windows_size() {
        assert_eq!(Room::of(START), Room { history: true, modes: true, small: false });
        assert_eq!(Room::of(Size::new(300.0, 420.0)), Room { history: false, modes: true, small: true });
        assert_eq!(Room::of(Size::new(700.0, 320.0)), Room { history: true, modes: false, small: true });
    }
}
