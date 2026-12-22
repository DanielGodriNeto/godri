//! Stack of recently closed tabs, for "reopen closed tab".

const CAP: usize = 20;

#[derive(Clone, Debug, PartialEq)]
pub struct ClosedTab {
    pub url: String,
    pub title: String,
}

#[derive(Clone, Default)]
pub struct ClosedStack(Vec<ClosedTab>);

impl ClosedStack {
    /// Remembers a closed tab; the oldest entry is dropped past 20.
    pub fn push(&mut self, tab: ClosedTab) {
        self.0.push(tab);
        if self.0.len() > CAP {
            self.0.remove(0);
        }
    }

    pub fn pop(&mut self) -> Option<ClosedTab> {
        self.0.pop()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(n: usize) -> ClosedTab {
        ClosedTab { url: format!("https://s.com/{n}"), title: n.to_string() }
    }

    #[test]
    fn pops_most_recent_first() {
        let mut s = ClosedStack::default();
        s.push(tab(1));
        s.push(tab(2));
        assert_eq!(s.len(), 2);
        assert_eq!(s.pop(), Some(tab(2)));
        assert_eq!(s.pop(), Some(tab(1)));
        assert_eq!(s.pop(), None);
    }

    #[test]
    fn keeps_only_the_last_twenty() {
        let mut s = ClosedStack::default();
        for n in 0..25 {
            s.push(tab(n));
        }
        assert_eq!(s.len(), 20);
        assert_eq!(s.pop(), Some(tab(24)));
        for _ in 0..19 {
            s.pop();
        }
        assert_eq!(s.pop(), None);
    }
}
