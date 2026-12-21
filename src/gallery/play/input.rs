#[derive(Clone, Copy, Debug)]
pub(crate) struct DragTransaction<T: Copy> {
    original: T,
    current: T,
}

impl<T: Copy> DragTransaction<T> {
    pub(crate) const fn begin(value: T) -> Self {
        Self {
            original: value,
            current: value,
        }
    }

    pub(crate) fn update(&mut self, value: T) -> T {
        self.current = value;
        value
    }

    pub(crate) const fn commit(self) -> T {
        self.current
    }

    pub(crate) const fn cancel(self) -> T {
        self.original
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/gallery/play/input.rs"]
mod tests;
