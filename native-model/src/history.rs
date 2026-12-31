/// Forward entries disappear on branching. Commit navigation only after the
/// destination has been resolved (including file system validation).
#[derive(Clone)]
pub(crate) struct History<T> {
    steps: Vec<T>,
    current: usize,
}

impl<T: PartialEq> History<T> {
    pub(crate) fn new(initial: T) -> Self {
        Self {
            steps: vec![initial],
            current: 0,
        }
    }

    pub(crate) fn push(&mut self, value: T) {
        if self.steps[self.current] == value {
            return;
        }
        self.steps.truncate(self.current + 1);
        self.steps.push(value);
        if self.steps.len() > 50 {
            self.steps.remove(0);
        }
        self.current = self.steps.len() - 1;
    }

    pub(crate) fn index(&self) -> usize {
        self.current
    }
    pub(crate) fn current_mut(&mut self) -> &mut T {
        &mut self.steps[self.current]
    }
    pub(crate) fn items(&self) -> &[T] {
        &self.steps
    }
    pub(crate) fn at(&self, i: usize) -> Option<&T> {
        self.steps.get(i)
    }
    pub(crate) fn commit(&mut self, i: usize) {
        self.current = i;
    }
    pub(crate) fn previous(&self) -> Option<usize> {
        self.current.checked_sub(1)
    }
    pub(crate) fn next(&self) -> Option<usize> {
        (self.current + 1 < self.steps.len()).then_some(self.current + 1)
    }
}
