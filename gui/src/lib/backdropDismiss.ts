/** Light-dismiss handlers for modal backdrops with correct drag semantics.
 *
 *  The naive pattern — `onclick` with `e.target === e.currentTarget` — has a
 *  hole in the UI Events spec: a click's target is the *nearest common
 *  inclusive ancestor* of the mousedown and mouseup targets. A press that
 *  starts inside the modal and ends on the backdrop (the classic
 *  text-selection drag that strays out of the input) therefore targets the
 *  backdrop itself, passes the naive check, and closes the dialog out from
 *  under the user — discarding in-progress input.
 *
 *  Correct light-dismiss requires the press to have STARTED on the backdrop
 *  as well as ended there. Track press origin on mousedown (which bubbles
 *  up from the modal content, so the flag is always set relative to the
 *  current gesture) and dismiss on mouseup only when both ends of the
 *  gesture were the backdrop itself. mouseup — unlike click — targets the
 *  exact element under the release point, so press-on-backdrop /
 *  release-inside-modal correctly does NOT dismiss either.
 *
 *  Usage: create one instance per modal at component init and bind the two
 *  handlers on the backdrop element in place of the old onclick:
 *
 *    const helpBackdrop = backdropDismiss(() => (showHelp = false));
 *    <div onmousedown={helpBackdrop.onmousedown} onmouseup={helpBackdrop.onmouseup}>
 */
export function backdropDismiss(dismiss: () => void): {
  onmousedown: (e: MouseEvent) => void;
  onmouseup: (e: MouseEvent) => void;
} {
  let pressStartedOnBackdrop = false;
  return {
    onmousedown: (e: MouseEvent) => {
      // Bubbled mousedowns from inside the modal have target !== currentTarget,
      // so every gesture re-arms the flag correctly regardless of how the
      // previous one ended.
      pressStartedOnBackdrop = e.target === e.currentTarget;
    },
    onmouseup: (e: MouseEvent) => {
      if (pressStartedOnBackdrop && e.target === e.currentTarget) dismiss();
      pressStartedOnBackdrop = false;
    },
  };
}
