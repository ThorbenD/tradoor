/**
 * A press followed until it lets go: `move` with each move of the pointer,
 * then `end` once, when it is released or the browser takes it away (a phone
 * scrolling, a dialog). Listens on the window unless told where. Gives back
 * how to stop early, for a panel closed mid-drag.
 */
export function pointerDrag(move: (e: PointerEvent) => void, end?: () => void, on: EventTarget = window): () => void {
  const moved = move as EventListener;
  const stop = () => {
    on.removeEventListener('pointermove', moved);
    on.removeEventListener('pointerup', done);
    on.removeEventListener('pointercancel', done);
  };
  const done = () => {
    stop();
    end?.();
  };
  on.addEventListener('pointermove', moved);
  on.addEventListener('pointerup', done);
  on.addEventListener('pointercancel', done);
  return stop;
}
