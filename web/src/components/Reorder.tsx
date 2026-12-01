import { type JSX, Show } from "solid-js";
import GripVertical from "lucide-solid/icons/grip-vertical";
import X from "lucide-solid/icons/x";
import type { Reorder } from "~/lib/reorder";
import { cn } from "~/lib/utils";

const handleClass =
  "flex h-8 w-6 shrink-0 cursor-grab items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-accent-foreground active:cursor-grabbing focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring";
const removeClass =
  "flex h-8 w-8 shrink-0 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-accent-foreground";

/**
 * A row in a reorderable list: a grip on the left to drag it by (or focus and press ↑ / ↓), its
 * content, and a remove button on the right. Without `editable`, just the content.
 */
export function ReorderRow(props: {
  reorder: Reorder;
  index: number;
  count: number;
  /** What a row is, for screen readers ("field", "column"). */
  what: string;
  editable: boolean;
  onRemove: () => void;
  children: JSX.Element;
}) {
  let row!: HTMLDivElement;
  let handle!: HTMLButtonElement;
  const r = () => props.reorder;
  const dragging = () => r().dragging() !== null;
  // A line where the dragged row would land: above this row, or below it when it's the last.
  const lineAbove = () => dragging() && r().gap() === props.index;
  const lineBelow = () => dragging() && props.index === props.count - 1 && r().gap() === props.count;
  const keyMove = (by: number) => {
    const to = props.index + by;
    if (to < 0 || to >= props.count) return;
    r().move(props.index, to);
    // The row's element moves with it; keep the focus on its grip.
    queueMicrotask(() => handle.focus());
  };
  return (
    <div
      ref={row}
      class={cn("relative flex items-start gap-1", r().dragging() === props.index && "opacity-40")}
      onDragOver={(e) => {
        if (!dragging()) return;
        e.preventDefault();
        if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
        const box = row.getBoundingClientRect();
        r().over(props.index + (e.clientY > box.top + box.height / 2 ? 1 : 0));
      }}
      onDrop={(e) => {
        if (!dragging()) return;
        e.preventDefault();
        r().drop();
      }}
    >
      <Show when={lineAbove()}>
        <div class="pointer-events-none absolute -top-[5px] left-0 right-0 h-0.5 rounded bg-primary" />
      </Show>
      <Show when={lineBelow()}>
        <div class="pointer-events-none absolute -bottom-[5px] left-0 right-0 h-0.5 rounded bg-primary" />
      </Show>
      <Show when={props.editable}>
        <button
          ref={handle}
          type="button"
          draggable="true"
          class={cn(handleClass, "mt-0.5")}
          aria-label={`Move ${props.what} ${props.index + 1} of ${props.count}: drag, or press the up and down arrow keys`}
          title="Drag to move"
          onDragStart={(e) => {
            if (!e.dataTransfer) return;
            e.dataTransfer.effectAllowed = "move";
            // Firefox only starts a drag that carries some data.
            e.dataTransfer.setData("text/plain", "");
            // Show the whole row moving, not just the grip.
            const box = row.getBoundingClientRect();
            e.dataTransfer.setDragImage(row, e.clientX - box.left, e.clientY - box.top);
            r().start(props.index);
          }}
          onDragEnd={() => r().end()}
          onKeyDown={(e) => {
            if (e.key === "ArrowUp" || e.key === "ArrowDown") {
              e.preventDefault();
              keyMove(e.key === "ArrowUp" ? -1 : 1);
            }
          }}
        >
          <GripVertical size={14} />
        </button>
      </Show>
      <div class="min-w-0 flex-1">{props.children}</div>
      <Show when={props.editable}>
        <button type="button" class={cn(removeClass, "mt-0.5")} onClick={() => props.onRemove()} aria-label={`Remove ${props.what} ${props.index + 1}`}>
          <X size={14} />
        </button>
      </Show>
    </div>
  );
}
