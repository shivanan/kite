/** Small movements that show where things come from and go. They are only for the eye: whatever they show has already happened. */

/** You told macOS that you'd rather not see things move. */
export const calm = matchMedia("(prefers-reduced-motion: reduce)");

const LEAVE = 140;
/** The gap closes once the row has almost gone, or one would be read through the other. */
const GAP = 90;
const CLOSE_UP = 170;

/**
 * Call it before rows leave a list, and what it returns after. The rows slide away, and the ones below close up.
 * `all` gives the rows and headings there are; headings are made anew each time, so they are known by their words.
 */
export function leaving(list: HTMLElement, all: () => HTMLElement[], gone: HTMLElement[]): () => void {
  const around = list.offsetParent;
  if (calm.matches || !around || !gone.length) return () => {};
  const scrolled = list.scrollTop;
  const seen = (top: number, height: number) => top + height > 0 && top < list.clientHeight;
  const topOf = (e: HTMLElement) => e.offsetTop - list.offsetTop - list.scrollTop;
  const nameOf = (e: HTMLElement) => (e.dataset.id ? e : e.textContent);
  const before = new Map(all().map((e) => [nameOf(e), topOf(e)]));
  const copies = gone.flatMap((row) => {
    const top = topOf(row);
    if (!seen(top, row.offsetHeight)) return [];
    const copy = row.cloneNode(true) as HTMLElement;
    copy.querySelector(".k-msg-actions")?.remove();
    copy.removeAttribute("data-id");
    copy.removeAttribute("role");
    Object.assign(copy.style, { top: `${top}px`, left: `${row.offsetLeft - list.offsetLeft}px`, width: `${row.offsetWidth}px` });
    return [copy];
  });
  return () => {
    if (copies.length) {
      // Over the list and not in it, so that nothing takes them for rows.
      const layer = document.createElement("div");
      layer.className = "k-leaving";
      layer.ariaHidden = "true";
      layer.append(...copies);
      Object.assign(layer.style, { top: `${list.offsetTop}px`, left: `${list.offsetLeft}px`, width: `${list.clientWidth}px`, height: `${list.clientHeight}px` });
      around.append(layer);
      for (const copy of copies) copy.animate([{ opacity: 1, translate: "0" }, { opacity: 0, translate: "56px" }], { duration: LEAVE, easing: "ease-out", fill: "forwards" });
      // Not when the animation ends: in a hidden window it may never do so.
      setTimeout(() => layer.remove(), LEAVE);
    }
    // The list may have moved as well, to keep your place.
    if (list.scrollTop !== scrolled) return;
    let moved = 0;
    const steps = all().flatMap((e): [HTMLElement, number][] => {
      const top = topOf(e);
      const old = before.get(nameOf(e));
      // One that wasn't loaded before comes up with those above it.
      if (old !== undefined) moved = old - top;
      return moved > 0 && seen(top, e.offsetHeight) ? [[e, moved]] : [];
    });
    for (const [e, by] of steps) e.animate([{ translate: `0 ${by}px` }, { translate: "0" }], { delay: GAP, fill: "backwards", duration: CLOSE_UP, easing: "cubic-bezier(.2, .8, .3, 1)", composite: "add" });
  };
}

/** Lets a panel pop up out of a point within it, once it is in place. */
export function pop(panel: HTMLElement, x: number, y: number) {
  panel.style.transformOrigin = `${x}px ${y}px`;
  panel.classList.add("is-popping");
}
