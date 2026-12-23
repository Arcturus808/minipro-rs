import { describe, it, expect } from "vitest";
import { backdropDismiss } from "./backdropDismiss";

// The handlers read only target/currentTarget, so stub events suffice —
// what these tests pin is the gesture semantics, not DOM plumbing.
function evt(target: object, currentTarget: object): MouseEvent {
  return { target, currentTarget } as unknown as MouseEvent;
}

describe("backdropDismiss", () => {
  it("dismisses on a plain backdrop click (press and release both on backdrop)", () => {
    let dismissed = 0;
    const h = backdropDismiss(() => dismissed++);
    const backdrop = {};
    h.onmousedown(evt(backdrop, backdrop));
    h.onmouseup(evt(backdrop, backdrop));
    expect(dismissed).toBe(1);
  });

  it("does NOT dismiss when the press starts inside the modal — the text-selection drag", () => {
    // The reported bug: drag-selecting input text, cursor strays outside
    // the modal before release. With the naive click-target check this
    // closed the dialog (click targets the nearest common ancestor — the
    // backdrop). Press origin must disqualify the dismissal.
    let dismissed = 0;
    const h = backdropDismiss(() => dismissed++);
    const backdrop = {};
    const inputInsideModal = {};
    h.onmousedown(evt(inputInsideModal, backdrop)); // bubbles to backdrop
    h.onmouseup(evt(backdrop, backdrop));
    expect(dismissed).toBe(0);
  });

  it("does NOT dismiss when the press starts on the backdrop but releases inside the modal", () => {
    // mouseup targets the exact release element (no ancestor resolution),
    // so this gesture is correctly inert too.
    let dismissed = 0;
    const h = backdropDismiss(() => dismissed++);
    const backdrop = {};
    const modalContent = {};
    h.onmousedown(evt(backdrop, backdrop));
    h.onmouseup(evt(modalContent, backdrop));
    expect(dismissed).toBe(0);
  });

  it("does not dismiss for gestures entirely inside the modal", () => {
    let dismissed = 0;
    const h = backdropDismiss(() => dismissed++);
    const backdrop = {};
    const modalContent = {};
    h.onmousedown(evt(modalContent, backdrop));
    h.onmouseup(evt(modalContent, backdrop));
    expect(dismissed).toBe(0);
  });

  it("re-arms correctly across gestures — a press inside the modal does not poison later backdrop clicks", () => {
    let dismissed = 0;
    const h = backdropDismiss(() => dismissed++);
    const backdrop = {};
    const modalContent = {};
    // Gesture 1: inside the modal.
    h.onmousedown(evt(modalContent, backdrop));
    h.onmouseup(evt(modalContent, backdrop));
    // Gesture 2: plain backdrop click must still dismiss.
    h.onmousedown(evt(backdrop, backdrop));
    h.onmouseup(evt(backdrop, backdrop));
    expect(dismissed).toBe(1);
  });

  it("recovers when a press on the backdrop never sees its mouseup (release outside the window)", () => {
    let dismissed = 0;
    const h = backdropDismiss(() => dismissed++);
    const backdrop = {};
    const modalContent = {};
    // Press on backdrop, release outside the window: no mouseup arrives.
    h.onmousedown(evt(backdrop, backdrop));
    // Next gesture entirely inside the modal must not inherit the stale flag.
    h.onmousedown(evt(modalContent, backdrop));
    h.onmouseup(evt(backdrop, backdrop));
    expect(dismissed).toBe(0);
  });
});
