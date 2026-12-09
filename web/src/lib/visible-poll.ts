/**
 * `run` every `ms` while the page is on screen, and once as soon as it comes
 * back: a tab left in the background asks the server nothing. Returns the stop.
 */
export function everyVisible(run: () => void, ms: number, doc: Pick<Document, 'hidden' | 'addEventListener' | 'removeEventListener'> = document): () => void {
  const timer = setInterval(() => {
    if (!doc.hidden) run();
  }, ms);
  const shown = () => {
    if (!doc.hidden) run();
  };
  doc.addEventListener('visibilitychange', shown);
  return () => {
    clearInterval(timer);
    doc.removeEventListener('visibilitychange', shown);
  };
}
