// Call after the menu is rendered. Returns a function that closes it.
export function openSmartMenu(button: HTMLElement, menu: HTMLElement, onClose?: () => void): () => void {
  const GAP = 8;
  const EDGE = 8;
  menu.setAttribute("popover", "manual"); // top layer: YouTube containers can't clip it
  Object.assign(menu.style, {
    position: "fixed",
    inset: "auto",
    margin: "0",
    boxSizing: "border-box",
    overflowY: "auto",
    overscrollBehavior: "contain",
  });
  menu.showPopover();

  function place() {
    const b = button.getBoundingClientRect();
    if (b.bottom < 0 || b.top > window.innerHeight) return close(); // button left the screen

    const scroll = menu.scrollTop;
    menu.style.maxHeight = "none";
    const full = menu.offsetHeight;
    const below = window.innerHeight - b.bottom - GAP - EDGE;
    const above = b.top - GAP - EDGE;
    const up = full > below && above > below;
    const height = Math.min(full, Math.max(0, up ? above : below));
    const maxLeft = document.documentElement.clientWidth - menu.offsetWidth - EDGE;

    menu.style.maxHeight = `${height}px`;
    menu.style.top = `${up ? b.top - GAP - height : b.bottom + GAP}px`;
    menu.style.left = `${Math.max(EDGE, Math.min(b.left, maxLeft))}px`;
    menu.scrollTop = scroll;
  }

  let frame = 0;
  function update(e?: Event) {
    if (e?.target === menu || frame) return; // ignore scrolling inside the list
    frame = requestAnimationFrame(() => {
      frame = 0;
      place();
    });
  }
  function outside(e: Event) {
    const path = e.composedPath();
    if (!path.includes(menu) && !path.includes(button)) close();
  }
  function esc(e: KeyboardEvent) {
    if (e.key === "Escape") close();
  }

  function close() {
    cancelAnimationFrame(frame);
    window.removeEventListener("scroll", update, true);
    window.removeEventListener("resize", update);
    document.removeEventListener("pointerdown", outside, true);
    document.removeEventListener("keydown", esc, true);
    document.removeEventListener("yt-navigate-start", close);
    if (menu.matches(":popover-open")) menu.hidePopover();
    onClose?.();
  }

  window.addEventListener("scroll", update, true);
  window.addEventListener("resize", update);
  document.addEventListener("pointerdown", outside, true);
  document.addEventListener("keydown", esc, true);
  document.addEventListener("yt-navigate-start", close);
  place();
  return close;
}

