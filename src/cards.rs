//! The in-game box's chat cards and how they move: fade and slide in, glide to their place, fade
//! out. Platform-independent; `hud` draws them.

use std::time::Instant;

use crate::chat::Line;

const FADE_IN: f32 = 0.22;
const FADE_OUT: f32 = 0.35;
/// How fast cards glide to their place (higher is faster).
const GLIDE: f32 = 14.0;

pub struct Card {
    pub line: Line,
    pub height: f32,
    /// Distance from the header to the card's nearest edge.
    pub y: f32,
    /// 0 = invisible, 1 = fully there.
    pub alpha: f32,
    born: Instant,
    leaving: Option<Instant>,
}

#[derive(Default)]
pub struct Stack {
    pub cards: Vec<Card>,
    last: Option<Instant>,
}

impl Stack {
    /// Move everything to `now`. `lines`: what should be shown, oldest first. `newest_near`: the
    /// newest card sits next to the header (box at the bottom of the screen). Returns whether
    /// something still moves.
    pub fn step(&mut self, now: Instant, lines: &[Line], newest_near: bool, gap: f32, measure: impl Fn(&Line) -> f32) -> bool {
        let dt = self.last.map_or(0.0, |t| now.duration_since(t).as_secs_f32()).min(0.1);
        self.last = Some(now);
        for c in &mut self.cards {
            if c.leaving.is_none() && !lines.contains(&c.line) {
                c.leaving = Some(now);
            }
        }
        self.cards
            .retain(|c| c.leaving.is_none_or(|t| now.duration_since(t).as_secs_f32() < FADE_OUT));
        let known = self.cards.len();
        for l in lines {
            if !self.cards.iter().any(|c| c.line == *l) {
                self.cards.push(Card {
                    line: l.clone(),
                    height: measure(l),
                    y: 0.0,
                    alpha: 0.0,
                    born: now,
                    leaving: None,
                });
            }
        }

        let mut moving = false;
        let mut place = 0.0;
        let count = self.cards.len();
        for n in 0..count {
            let i = if newest_near { count - 1 - n } else { n };
            let c = &mut self.cards[i];
            let shown = (now.duration_since(c.born).as_secs_f32() / FADE_IN).min(1.0);
            // Ease out: quick start, soft landing.
            c.alpha = 1.0 - (1.0 - shown).powi(3);
            if let Some(t) = c.leaving {
                c.alpha *= 1.0 - (now.duration_since(t).as_secs_f32() / FADE_OUT).min(1.0);
                moving = true;
                continue;
            }
            if i >= known {
                c.y = place;
            } else {
                c.y += (place - c.y) * (1.0 - (-GLIDE * dt).exp());
                if (place - c.y).abs() < 0.3 {
                    c.y = place;
                }
            }
            moving |= shown < 1.0 || c.y != place;
            place += c.height + gap;
        }
        moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::line;
    use std::time::Duration;

    fn settle(s: &mut Stack, now: &mut Instant, lines: &[Line], near: bool) {
        for _ in 0..200 {
            *now += Duration::from_millis(16);
            if !s.step(*now, lines, near, 6.0, |_| 30.0) {
                return;
            }
        }
        panic!("never settles");
    }

    #[test]
    fn cards_fade_in_stack_and_leave() {
        let (a, b) = (line("a", "", "1"), line("b", "", "2"));
        let mut s = Stack::default();
        let mut now = Instant::now();
        assert!(s.step(now, std::slice::from_ref(&a), false, 6.0, |_| 30.0));
        assert_eq!(s.cards[0].alpha, 0.0);
        settle(&mut s, &mut now, &[a.clone(), b.clone()], false);
        assert_eq!((s.cards[0].y, s.cards[1].y, s.cards[1].alpha), (0.0, 36.0, 1.0));
        // The oldest goes: it fades where it is, the other glides into its place.
        now += Duration::from_millis(16);
        assert!(s.step(now, std::slice::from_ref(&b), false, 6.0, |_| 30.0));
        assert_eq!(s.cards.len(), 2);
        assert!(s.cards[1].y > 0.0 && s.cards[1].y < 36.0);
        settle(&mut s, &mut now, std::slice::from_ref(&b), false);
        assert_eq!((s.cards.len(), s.cards[0].y), (1, 0.0));
        settle(&mut s, &mut now, &[], false);
        assert!(s.cards.is_empty());
    }

    #[test]
    fn newest_sits_next_to_a_bottom_header() {
        let lines = [line("a", "", "1"), line("b", "", "2")];
        let mut s = Stack::default();
        let mut now = Instant::now();
        settle(&mut s, &mut now, &lines, true);
        assert_eq!((s.cards[0].y, s.cards[1].y), (36.0, 0.0));
    }
}
