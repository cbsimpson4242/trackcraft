// SPDX-License-Identifier: GPL-3.0-or-later
//! Where somebody went who reads the pages, if the program has no place of its
//! own for the keys there, as on the cells of a table. It holds until the keys
//! of the program go elsewhere.
use super::tree::{Id, Tree};

#[derive(Default)]
pub(super) struct Near {
    at: Option<Id>,
    /// What had the keys when they went there.
    own: Option<Id>,
}
impl Near {
    pub fn go(&mut self, id: Id) {
        *self = Self {
            at: Some(id),
            own: None,
        };
    }
    /// What has the focus in this tree, of which `own` has the keys.
    pub fn focus(&mut self, t: &Tree, own: Option<usize>) -> Option<usize> {
        let now = own.map(|i| t.nodes[i].id);
        let held = self.own.is_none() || self.own == now;
        match self.at.and_then(|id| t.find(id)).filter(|_| held) {
            Some(i) => {
                self.own = now;
                Some(i)
            }
            None => {
                *self = Self::default();
                own
            }
        }
    }
}
