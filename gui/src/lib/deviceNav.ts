// Keyboard-navigation model for the device selector list.
//
// Pure, DOM-free logic so the movement rules are unit-testable; the
// component (DeviceSelector.svelte) wires these to focus and scrolling.
//
// Model: single-select listbox semantics — selection follows the cursor.
// There is exactly one highlight, and it always means "selected device",
// matching what click already did. The navigable sequence is the visual
// row order in the scroll panel: autodetect matches first, then favorites
// (when expanded), then search results. The same device name can appear
// in several sections at once (a favorited device inside search results),
// so entries are identity-keyed by (section, name), not name alone.

export type NavSection = "auto" | "fav" | "res";

export interface NavEntry {
  section: NavSection;
  name: string;
  /** Position within the unpaged results array — only for `res` entries;
   *  the paginated view derives the required page flip from this. */
  resIndex?: number;
}

/** Builds the navigation sequence in visual order: autodetect matches,
 *  then favorites, then the full (unpaged) search results. */
export function buildNavSequence(
  auto: string[],
  favorites: string[],
  results: string[],
): NavEntry[] {
  return [
    ...auto.map((name) => ({ section: "auto" as const, name })),
    ...favorites.map((name) => ({ section: "fav" as const, name })),
    ...results.map((name, i) => ({ section: "res" as const, name, resIndex: i })),
  ];
}

/** Index of an entry in the sequence, matching on section AND name —
 *  the same device can legitimately appear in two sections at once. */
export function navIndexOf(
  seq: NavEntry[],
  section: NavSection,
  name: string,
): number {
  return seq.findIndex((e) => e.section === section && e.name === name);
}

/** First sequence position of a device name in any section, or -1.
 *  Used when only the selected name is known, not which visible copy
 *  of it the user is interacting with. */
export function navIndexOfName(seq: NavEntry[], name: string): number {
  return seq.findIndex((e) => e.name === name);
}

/** Computes the target index for an arrow move.
 *
 *  - `pos` is the current position, or -1 for "no current row" (nothing
 *    focused or selected-visible). From there, Down enters at the first
 *    row and Up at the last — matching native list behavior.
 *  - Movement clamps at the ends instead of wrapping: repeating an arrow
 *    at the boundary must not silently teleport the selection to the
 *    opposite end of a long list.
 */
export function moveIndex(len: number, pos: number, delta: 1 | -1): number {
  if (len === 0) return -1;
  if (pos < 0) return delta > 0 ? 0 : len - 1;
  const t = pos + delta;
  return Math.min(Math.max(t, 0), len - 1);
}

/** Index of the sequence boundary for Home/End navigation. */
export function boundaryIndex(len: number, end: boolean): number {
  if (len === 0) return -1;
  return end ? len - 1 : 0;
}
