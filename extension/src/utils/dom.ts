// Shared DOM & Shadow DOM traversal helpers for EDM content scripts

export function queryAllDeep<T extends Element>(root: ParentNode, selector: string, out: T[] = []): T[] {
  try {
    out.push(...Array.from(root.querySelectorAll<T>(selector)));
  } catch {
    // Ignore invalid selector edge cases
  }
  const children = root.querySelectorAll("*");
  for (let i = 0; i < children.length; i++) {
    const sr = (children[i] as HTMLElement).shadowRoot;
    if (sr) queryAllDeep(sr, selector, out);
  }
  return out;
}

export function isVisibleElement(el: Element | null): el is HTMLElement {
  if (!(el instanceof HTMLElement)) return false;
  const r = el.getBoundingClientRect();
  if (r.width < 4 || r.height < 4) return false;
  const cs = window.getComputedStyle(el);
  return cs.display !== "none" && cs.visibility !== "hidden" && cs.opacity !== "0";
}

// Walk out of vertical column wrappers so injected buttons land inside the horizontal toolbar row
export function findRowInsertionAnchor(el: HTMLElement, stopAt?: Element | null): HTMLElement {
  let cur: HTMLElement = el;
  for (let i = 0; i < 6; i++) {
    const parent = cur.parentElement;
    if (!parent || parent === stopAt || parent === document.body) break;
    const cs = window.getComputedStyle(parent);
    if (
      (cs.display === "flex" || cs.display === "inline-flex") &&
      cs.flexDirection.startsWith("row")
    ) {
      return cur;
    }
    cur = parent;
  }
  return el;
}
