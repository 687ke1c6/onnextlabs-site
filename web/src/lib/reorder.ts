import { createSignal } from "solid-js";

/** Moves `list[from]` to `to` in place (for a store's `produce`). */
export function moveItem<T>(list: T[], from: number, to: number) {
  if (from === to || from < 0 || to < 0 || from >= list.length || to >= list.length) return;
  const [item] = list.splice(from, 1);
  list.splice(to, 0, item);
}

/**
 * One list's drag-to-reorder state, shared by its {@link ReorderRow}s. `move(from, to)` puts the
 * item at index `from` at index `to`.
 */
export function createReorder(move: (from: number, to: number) => void) {
  // The row being dragged, and where it would go: the index of the row it would go in front of
  // (the list's length for the end).
  const [dragging, setDragging] = createSignal<number | null>(null);
  const [gap, setGap] = createSignal<number | null>(null);
  return {
    move,
    dragging,
    gap,
    start(i: number) {
      setDragging(i);
      setGap(null);
    },
    over(gapAt: number) {
      if (dragging() !== null) setGap(gapAt);
    },
    end() {
      setDragging(null);
      setGap(null);
    },
    drop() {
      const from = dragging();
      const at = gap();
      setDragging(null);
      setGap(null);
      if (from === null || at === null) return;
      // Taking the row out shifts the ones after it up one.
      const to = at > from ? at - 1 : at;
      if (to !== from) move(from, to);
    },
  };
}
export type Reorder = ReturnType<typeof createReorder>;
