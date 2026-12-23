//! What was read so far as a tree: tab, icon, small icon, heading, setting.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Branch {
    pub name: String,
    pub branches: Vec<Branch>,
    pub leaves: Vec<Leaf>,
    /// The parts of this page that went by too fast.
    pub skipped: Vec<String>,
    /// It's the page that's open in the game.
    pub open_now: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Leaf {
    pub name: String,
    /// None when only its name was seen.
    pub value: Option<String>,
    /// Why it's missing, or why a person should look at it.
    pub doubt: Option<String>,
    /// It does nothing, as its list is set to none.
    pub unused: bool,
}

impl Branch {
    /// The branch these names lead to, made when it isn't there yet.
    pub fn at(&mut self, names: impl IntoIterator<Item = String>) -> &mut Self {
        names.into_iter().fold(self, |on, name| {
            let i = on.branches.iter().position(|b| b.name == name).unwrap_or_else(|| {
                on.branches.push(Self { name, ..Self::default() });
                on.branches.len() - 1
            });
            &mut on.branches[i]
        })
    }

    /// How much in it is missing or in doubt.
    pub fn doubts(&self) -> usize {
        let own = self.skipped.len() + self.leaves.iter().filter(|l| l.doubt.is_some()).count();
        own + self.branches.iter().map(Self::doubts).sum::<usize>()
    }

    pub fn is_empty(&self) -> bool {
        self.leaves.is_empty() && self.skipped.is_empty() && self.branches.iter().all(Self::is_empty)
    }
}
