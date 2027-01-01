// SPDX-License-Identifier: GPL-3.0-or-later
//! What is not as it has to be, and how close the rest comes to that.
use super::aims::Span;
use crate::audio::exact::Exact;

/// A judgement. `near` is how far the closest of all measured values is from its
/// limit, where one is a comfortable distance and less than nothing is a fault.
#[derive(Clone, Debug)]
pub struct Sheet {
    pub wrong: Vec<String>,
    pub near: f64,
    pub closest: String,
}
impl Default for Sheet {
    fn default() -> Self {
        Self {
            wrong: vec![],
            near: 1.,
            closest: String::new(),
        }
    }
}
impl Sheet {
    pub fn want(&mut self, ok: bool, what: String) {
        if !ok {
            self.wrong.push(what);
        }
    }
    /// The same of something that has a measure. `left` is what there is to the
    /// limit, and `one` what would be plenty.
    fn held(&mut self, left: f64, one: f64, what: String) {
        let near = left / one;
        if near < self.near {
            self.near = near;
            self.closest = what.clone();
        }
        self.want(left >= 0., what);
    }
    pub fn least(&mut self, x: f64, limit: f64, one: f64, what: String) {
        self.held(x - limit, one, what);
    }
    pub fn most(&mut self, x: f64, limit: f64, one: f64, what: String) {
        self.held(limit - x, one, what);
    }
    pub fn inside(&mut self, x: f64, span: Span, one: f64, what: String) {
        self.held((x - span.0).min(span.1 - x), one, what);
    }
    /// Times and frequencies, where one is half as much again. Nothing is closer
    /// than nothing, and nothing later than ever.
    pub fn ratio(&mut self, x: f64, span: Span, what: String) {
        let far = |a: f64, b: f64| ((a + 1.) / (b + 1.)).xlog2() / 1.5f64.xlog2();
        let low = if span.0 <= 0. && x >= span.0 {
            9.
        } else {
            far(x, span.0)
        };
        let high = if span.1 >= super::aims::EVER && x <= span.1 {
            9.
        } else {
            far(span.1, x)
        };
        self.held(low.min(high), 1., what);
    }
}
