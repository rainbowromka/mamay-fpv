//! История отмены и повтора операций с растрами сцены.
//!
//! Хранит только снимки `SceneDocument` (структуры слоёв и пути к картинкам,
//! без пикселей и GPU-ресурсов). Один жест мыши открывается через `begin`,
//! фиксируется при отпускании через `commit` (один шаг) или отбрасывается
//! через `cancel_gesture` (например, при `Esc`) без записи в историю и без
//! потери стопки повтора.

use crate::scene::SceneDocument;

/// Максимальное число шагов отмены по умолчанию.
pub const DEFAULT_HISTORY_CAPACITY: usize = 100;

#[derive(Debug)]
pub struct History {
    undo: Vec<SceneDocument>,
    redo: Vec<SceneDocument>,
    pending: Option<SceneDocument>,
    capacity: usize,
}

impl Default for History {
    fn default() -> Self {
        Self::new(DEFAULT_HISTORY_CAPACITY)
    }
}

impl History {
    pub fn new(capacity: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            pending: None,
            capacity: capacity.max(1),
        }
    }

    /// Фиксирует атомарную операцию: `before` — снимок документа до неё.
    /// Новая операция очищает стопку повтора.
    pub fn push(&mut self, before: SceneDocument) {
        self.pending = None;
        self.push_undo(before);
        self.redo.clear();
    }

    /// Запоминает состояние на начало жеста мыши (без изменения истории).
    pub fn begin(&mut self, before: SceneDocument) {
        self.pending = Some(before);
    }

    /// Завершает жест: если документ изменился относительно начала жеста,
    /// состояние «до» попадает в историю одним шагом, иначе шаг не создаётся.
    pub fn commit(&mut self, after: &SceneDocument) {
        if let Some(before) = self.pending.take()
            && &before != after
        {
            self.push(before);
        }
    }

    /// Сбрасывает незавершённый жест без записи в историю; стопки undo/redo
    /// не трогает.
    pub fn cancel_gesture(&mut self) {
        self.pending = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Возвращает предыдущее состояние, перенося `current` в стопку повтора;
    /// `None`, если история пуста.
    pub fn undo(&mut self, current: &SceneDocument) -> Option<SceneDocument> {
        self.pending = None;
        let previous = self.undo.pop()?;
        self.redo.push(current.clone());
        self.trim_redo();
        Some(previous)
    }

    /// Возвращает следующее состояние, перенося `current` в стопку отмены;
    /// `None`, если повторять нечего.
    pub fn redo(&mut self, current: &SceneDocument) -> Option<SceneDocument> {
        self.pending = None;
        let next = self.redo.pop()?;
        self.push_undo(current.clone());
        Some(next)
    }

    /// Полная очистка истории (например, после загрузки нового документа).
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.pending = None;
    }

    fn push_undo(&mut self, state: SceneDocument) {
        if self.undo.last() == Some(&state) {
            return;
        }
        self.undo.push(state);
        if self.undo.len() > self.capacity {
            let excess = self.undo.len() - self.capacity;
            self.undo.drain(..excess);
        }
    }

    fn trim_redo(&mut self) {
        if self.redo.len() > self.capacity {
            let excess = self.redo.len() - self.capacity;
            self.redo.drain(..excess);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc_with_shift(dx: f32) -> SceneDocument {
        let mut scene = SceneDocument::new();
        scene.half_extent += dx;
        scene
    }

    #[test]
    fn push_undo_redo_walks_states_in_order() {
        let mut history = History::default();
        let s0 = doc_with_shift(0.0);
        let s1 = doc_with_shift(1.0);
        let s2 = doc_with_shift(2.0);
        assert!(!history.can_undo());
        assert!(history.undo(&s0).is_none());

        history.push(s0.clone());
        history.push(s1.clone());
        assert!(history.can_undo());
        assert!(!history.can_redo());

        let u1 = history.undo(&s2).expect("есть шаг отмены");
        assert_eq!(u1, s1);
        assert!(history.can_redo());
        let u0 = history.undo(&u1).expect("есть ещё один шаг отмены");
        assert_eq!(u0, s0);
        assert!(!history.can_undo());
        assert!(history.undo(&s0).is_none());

        let r1 = history.redo(&u0).expect("есть шаг повтора");
        assert_eq!(r1, s1);
        let r2 = history.redo(&r1).expect("есть второй шаг повтора");
        assert_eq!(r2, s2);
        assert!(!history.can_redo());
    }

    #[test]
    fn new_operation_clears_redo_stack() {
        let mut history = History::default();
        let s0 = doc_with_shift(0.0);
        let s1 = doc_with_shift(1.0);
        history.push(s0.clone());
        assert_eq!(history.undo(&s1), Some(s0.clone()));
        assert!(history.can_redo());

        history.push(s0);
        assert!(!history.can_redo());
        assert!(history.redo(&s1).is_none());
    }

    #[test]
    fn gesture_is_one_step_and_cancel_preserves_redo() {
        let mut history = History::default();
        let s0 = doc_with_shift(0.0);
        history.push(s0.clone());
        assert_eq!(history.undo(&doc_with_shift(5.0)), Some(s0.clone()));
        assert!(history.can_redo());

        // Отменённый жест не создаёт шага и не очищает redo.
        history.begin(s0.clone());
        history.cancel_gesture();
        assert!(!history.can_undo());
        assert!(history.can_redo());

        // Жест без изменений тоже не создаёт шага.
        history.begin(s0.clone());
        history.commit(&s0);
        assert!(!history.can_undo());

        // Жест с изменениями — ровно один шаг.
        let s2 = doc_with_shift(2.0);
        history.begin(s0.clone());
        history.commit(&s2);
        assert!(history.can_undo());
        assert!(!history.can_redo(), "завершённый новый жест очищает redo");
        assert_eq!(history.undo(&s2), Some(s0));
        assert!(history.undo(&s2).is_none(), "один жест — один шаг отмены");
    }

    #[test]
    fn capacity_limits_undo_stack() {
        let mut history = History::new(2);
        history.push(doc_with_shift(0.0));
        history.push(doc_with_shift(1.0));
        history.push(doc_with_shift(2.0));
        let current = doc_with_shift(3.0);
        let u2 = history.undo(&current).unwrap();
        let u1 = history.undo(&u2).unwrap();
        assert_eq!(u1, doc_with_shift(1.0));
        assert!(history.undo(&u1).is_none(), "самый старый шаг вытеснен лимитом");
    }
}
