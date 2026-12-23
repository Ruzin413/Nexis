//! The drop-down for a symbol: groups, a search by name or code, and those
//! used last. It stays open, so that several can be put in one after the
//! other; the page goes on being used beside it.

use gpui::{
    Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Global, KeyDownEvent,
    MouseButton, SharedString, Subscription, Window, div, prelude::*, px,
};

use crate::controls::{muted, search_field};
use crate::names::Named;
use crate::prompt::{Pressed, Prompt};
use crate::theme::{self, rgb};

/// Symbols by group, each with the words it is found by.
pub const GROUPS: [(&str, &str); 8] = [
    (
        "Common",
        "© copyright|® registered|™ trademark|° degree|± plus minus|× times multiply|÷ divide|\
         € euro|£ pound|¥ yen yuan|₹ rupee india|रु rupee nepal|¢ cent|§ section|¶ paragraph|\
         † dagger|‡ double dagger|• bullet|… ellipsis dots|– en dash|— em dash|‰ per mille|\
         № number|℃ celsius|℉ fahrenheit|½ half|¼ quarter|¾ three quarters|² squared|³ cubed|\
         ✓ check tick|✗ cross|★ star|☆ star outline|♥ heart|☎ phone|✉ mail envelope|⚠ warning|\
         ☐ box|☑ box ticked",
    ),
    (
        "Arrows",
        "← left arrow|→ right arrow|↑ up arrow|↓ down arrow|↔ left right arrow|↕ up down arrow|\
         ↖ up left arrow|↗ up right arrow|↘ down right arrow|↙ down left arrow|⇐ left double arrow|\
         ⇒ right double arrow implies|⇑ up double arrow|⇓ down double arrow|⇔ if and only if|\
         ↩ return back|↪ forward|↻ clockwise|↺ anticlockwise|➔ heavy arrow|➢ arrowhead|▶ play|\
         ◀ back triangle|▲ up triangle|▼ down triangle",
    ),
    (
        "Mathematics",
        "≈ almost equal|≠ not equal|≤ less or equal|≥ greater or equal|≡ identical|∞ infinity|\
         √ square root|∛ cube root|∑ sum|∏ product|∫ integral|∂ partial|∆ increment delta|∇ nabla|\
         ∈ element of|∉ not element of|⊂ subset|⊆ subset or equal|∪ union|∩ intersection|∅ empty set|\
         ∀ for all|∃ there exists|∧ and|∨ or|¬ not|⊥ perpendicular|∥ parallel|∠ angle|∝ proportional|\
         ∴ therefore|∵ because|⋅ dot|− minus|¹ to the first|⁴ to the fourth|₀ index zero|₁ index one|\
         ₂ index two|₃ index three|⅓ third|⅔ two thirds|⅛ eighth",
    ),
    (
        "Greek",
        "α alpha|β beta|γ gamma|δ delta|ε epsilon|ζ zeta|η eta|θ theta|ι iota|κ kappa|λ lambda|\
         μ mu micro|ν nu|ξ xi|ο omicron|π pi|ρ rho|σ sigma|τ tau|υ upsilon|φ phi|χ chi|ψ psi|ω omega|\
         Γ Gamma|Δ Delta|Θ Theta|Λ Lambda|Ξ Xi|Π Pi|Σ Sigma|Φ Phi|Ψ Psi|Ω Omega ohm",
    ),
    (
        "Money",
        "$ dollar|€ euro|£ pound|¥ yen yuan|₹ rupee india|₨ rupee|৳ taka|₽ rouble ruble|₩ won|\
         ₺ lira|₫ dong|฿ baht|₿ bitcoin|¢ cent|₪ shekel|₦ naira|₱ peso|¤ currency",
    ),
    (
        "Devanagari",
        "ॐ om|। danda full stop|॥ double danda|॰ abbreviation|ऽ avagraha|० zero|१ one|२ two|\
         ३ three|४ four|५ five|६ six|७ seven|८ eight|९ nine|ऋ ri|ॠ rri|ऌ li|ङ nga|ञ nya|\
         क़ qa|ख़ kha|ग़ gha|ज़ za|ड़ dda|ढ़ rha|फ़ fa",
    ),
    (
        "Letters",
        "À A grave|Á A acute|Â A circumflex|Ã A tilde|Ä A umlaut|Å A ring|Æ AE|Ç C cedilla|\
         È E grave|É E acute|Ê E circumflex|Ë E umlaut|Í I acute|Î I circumflex|Ñ N tilde|\
         Ó O acute|Ô O circumflex|Ö O umlaut|Ø O stroke|Œ OE|Š S caron|Ú U acute|Ü U umlaut|\
         ß sharp s|à a grave|á a acute|â a circumflex|ã a tilde|ä a umlaut|å a ring|æ ae|ç c cedilla|\
         è e grave|é e acute|ê e circumflex|ë e umlaut|í i acute|î i circumflex|ñ n tilde|ó o acute|\
         ô o circumflex|ö o umlaut|ø o stroke|œ oe|š s caron|ú u acute|ü u umlaut|ā a macron|\
         ī i macron|ū u macron|ṛ r dot|ṣ s dot|ś s acute|ṇ n dot|ṭ t dot|ḍ d dot|ñ n tilde",
    ),
    (
        "Quotes and shapes",
        "‘ left single quote|’ right single quote apostrophe|“ left double quote|\
         ” right double quote|« left guillemet|» right guillemet|‹ left angle quote|\
         › right angle quote|¡ inverted exclamation|¿ inverted question|■ square|□ square outline|\
         ● circle|○ circle outline|◆ diamond|◇ diamond outline|♠ spade|♣ club|♦ diamond suit|\
         ☀ sun|☁ cloud|☂ umbrella|☺ smile|♪ note music|♫ notes music|✂ scissors|✎ pencil|\
         ❶ one|❷ two|❸ three|❹ four|❺ five|① one|② two|③ three|④ four|⑤ five",
    ),
];

type Symbol = (SharedString, SharedString);

/// The symbols of a group with the words for them.
fn of_group(group: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    group.split('|').filter_map(|s| s.trim().split_once(' '))
}

/// The symbols `query` names, by the beginning of a word or by code: `rupee`,
/// `U+0950`.
pub fn found(query: &str) -> Vec<Symbol> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let code = query.strip_prefix("u+").unwrap_or(&query);
    let hex = (2..=6).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_hexdigit());
    let by_code = hex
        .then(|| u32::from_str_radix(code, 16).ok())
        .flatten()
        .and_then(char::from_u32)
        // Not what files cannot hold, or what cannot be seen.
        .filter(|c| {
            !c.is_whitespace() && !c.is_control() && !matches!(*c as u32 & 0xFFFF, 0xFFFE | 0xFFFF)
        });
    let mut all: Vec<Symbol> = by_code
        .map(|c| (c.to_string().into(), format!("U+{:04X}", c as u32).into()))
        .into_iter()
        .collect();
    for (symbol, words) in GROUPS.iter().flat_map(|g| of_group(g.1)) {
        let lower = words.to_lowercase();
        let hit = lower.starts_with(&query) || lower.split(' ').any(|w| w.starts_with(&query));
        if (hit || symbol == query) && !all.iter().any(|(s, _)| s == symbol) {
            all.push((symbol.into(), words.into()));
        }
    }
    all
}

fn words_of(symbol: &str) -> SharedString {
    let known = GROUPS
        .iter()
        .flat_map(|g| of_group(g.1))
        .find(|s| s.0 == symbol);
    known.map_or("", |s| s.1).into()
}

/// Symbols used last, the newest first. The app keeps them in its settings.
#[derive(Clone, Default, PartialEq)]
pub struct Recent(pub Vec<SharedString>);

impl Global for Recent {}

/// The symbol chosen.
pub struct Chosen(pub SharedString);

pub struct SymbolPicker {
    find: Entity<Prompt>,
    focus: FocusHandle,
    group: usize,
    shown: Vec<Symbol>,
    at: usize,
    _watch: [Subscription; 2],
}

impl EventEmitter<Chosen> for SymbolPicker {}
impl EventEmitter<DismissEvent> for SymbolPicker {}

impl Focusable for SymbolPicker {
    /// The search box: typing begins a search at once.
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.find.focus_handle(cx)
    }
}

const COLUMNS: usize = 10;
const TILE: f32 = 32.;

impl SymbolPicker {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let find = cx.new(|cx| Prompt::search("Find by name or code", cx));
        let _watch = [
            cx.observe(&find, |this, _, cx| this.search(cx)),
            cx.subscribe_in(&find, window, |this, _, key: &Pressed, window, cx| {
                match key {
                    Pressed::Enter => this.choose(this.at, cx),
                    Pressed::Down => window.focus(&this.focus, cx),
                    Pressed::Up => {}
                }
                cx.notify();
            }),
        ];
        let mut this = Self {
            find,
            focus: cx.focus_handle(),
            group: 0,
            shown: Vec::new(),
            at: 0,
            _watch,
        };
        this.show(0);
        this
    }

    /// Opens with a group, such as "Money".
    pub fn group(mut self, name: &str) -> Self {
        if let Some(i) = GROUPS.iter().position(|g| g.0 == name) {
            self.show(i);
        }
        self
    }

    fn show(&mut self, group: usize) {
        self.group = group;
        self.at = 0;
        self.shown = of_group(GROUPS[group].1)
            .map(|(s, w)| (s.into(), w.into()))
            .collect();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let query = self.find.read(cx).text().trim().to_owned();
        if query.is_empty() {
            self.show(self.group);
        } else {
            self.shown = found(&query);
            self.at = 0;
        }
        cx.notify();
    }

    fn choose(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((symbol, _)) = self.shown.get(i).cloned() else {
            return;
        };
        self.at = i;
        self.put(symbol, cx);
    }

    fn put(&mut self, symbol: SharedString, cx: &mut Context<Self>) {
        let list = &mut cx.default_global::<Recent>().0;
        // One that is there stays where it is: the next click may be on it.
        if !list.contains(&symbol) {
            list.insert(0, symbol.clone());
            list.truncate(COLUMNS);
        }
        cx.emit(Chosen(symbol));
        cx.notify();
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = e.keystroke.key.as_str();
        let here = self.focus.is_focused(window);
        let last = self.shown.len().saturating_sub(1);
        match key {
            "escape" => cx.emit(DismissEvent),
            "tab" if here => window.focus(&self.find.focus_handle(cx), cx),
            "tab" => window.focus(&self.focus, cx),
            "enter" | "space" if here => self.choose(self.at, cx),
            "left" if here => self.at = self.at.saturating_sub(1),
            "right" if here => self.at = (self.at + 1).min(last),
            "down" if here => self.at = (self.at + COLUMNS).min(last),
            "up" if here && self.at < COLUMNS => window.focus(&self.find.focus_handle(cx), cx),
            "up" if here => self.at -= COLUMNS,
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn tile(
        symbol: SharedString,
        id: (&'static str, usize),
        on: bool,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .named(symbol.clone())
            .size(px(TILE))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded_sm()
            .border_1()
            .border_color(rgb(if on { theme::FOCUS } else { theme::PANEL }))
            .text_size(px(18.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::HOVER)))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .child(symbol)
    }
}

impl Render for SymbolPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let searching = !self.find.read(cx).is_empty();
        let here = self.focus.is_focused(window);
        let tiles: Vec<_> = self
            .shown
            .iter()
            .enumerate()
            .map(|(i, (symbol, _))| {
                Self::tile(symbol.clone(), ("symbol", i), i == self.at)
                    .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                        if *inside && this.at != i {
                            this.at = i;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(i, cx)))
            })
            .collect();
        let none = tiles.is_empty();
        let recent = cx.try_global::<Recent>().cloned().unwrap_or_default().0;
        let last: Vec<_> = recent
            .into_iter()
            .enumerate()
            .map(|(i, symbol)| {
                let words = words_of(&symbol);
                Self::tile(symbol.clone(), ("last", i), false)
                    .tooltip(crate::shell::ribbon::tip(words, "", ""))
                    .on_click(cx.listener(move |this, _, _, cx| this.put(symbol.clone(), cx)))
            })
            .collect();
        let groups = GROUPS.iter().enumerate().map(|(i, (name, _))| {
            let on = i == self.group && !searching;
            div()
                .id(("group", i))
                .px_2()
                .py_0p5()
                .rounded_sm()
                .cursor_pointer()
                .map(|d| match on {
                    true => d.bg(rgb(theme::SELECTED)),
                    false => d.hover(|s| s.bg(rgb(theme::HOVER))),
                })
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .child(*name)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.show(i);
                    if !this.find.read(cx).is_empty() {
                        this.find.update(cx, |p, cx| p.set_text("", cx));
                    }
                    cx.notify();
                }))
        });
        let groups: Vec<_> = groups.collect();
        // The one marked, large enough to tell it from others like it.
        let seen = self.shown.get(self.at).map(|(symbol, words)| {
            let code: Vec<_> = symbol
                .chars()
                .map(|c| format!("U+{:04X}", c as u32))
                .collect();
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .w(px(48.))
                        .flex()
                        .justify_center()
                        .text_size(px(30.))
                        .line_height(px(40.))
                        .child(symbol.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(words.clone()))
                        .child(muted(code.join(" "))),
                )
        });
        div()
            .id("symbols")
            .key_context("SymbolPicker")
            .on_key_down(cx.listener(Self::key))
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .w(px(TILE * COLUMNS as f32 + 18.))
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .child(search_field(self.find.clone()))
            .child(div().flex().flex_wrap().children(groups))
            .when(!last.is_empty() && !searching, |d| {
                d.child(muted("Used last"))
                    .child(div().flex().children(last))
            })
            .child(
                div()
                    .id("symbol-tiles")
                    .track_focus(&self.focus)
                    .flex()
                    .flex_wrap()
                    .content_start()
                    .h(px(TILE * 5.))
                    .overflow_y_scroll()
                    .border_t_1()
                    .border_color(rgb(if here { theme::FOCUS } else { theme::BORDER }))
                    .children(tiles)
                    .when(none, |d| {
                        d.child(div().p_2().child(muted(
                            "Nothing found. Try another word, or a code such as U+0950.",
                        )))
                    }),
            )
            .children(seen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_are_found_by_name_and_code() {
        let first = |q: &str| found(q).first().map(|s| s.0.to_string());
        assert_eq!(first("U+0950").as_deref(), Some("ॐ"));
        assert_eq!(first("rupee").as_deref(), Some("₹"));
        assert!(found("nepal").iter().any(|s| s.0 == "रु"));
        assert!(found("arrow").len() > 10);
        assert_eq!(found("d800"), Vec::new());
        assert_eq!(found("  "), Vec::new());
        assert_eq!(found("₹").len(), 1);
    }

    #[test]
    fn every_symbol_has_a_name_and_is_seen() {
        for (group, all) in GROUPS {
            let count = all.split('|').count();
            assert_eq!(of_group(all).count(), count, "{group}");
            for (symbol, words) in of_group(all) {
                assert!(!symbol.is_empty() && !words.trim().is_empty(), "{group}");
                assert!(symbol.chars().count() <= 2, "{symbol}");
            }
        }
    }
}
