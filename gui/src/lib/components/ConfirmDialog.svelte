<script lang="ts">
  import { Modal } from "@skeletonlabs/skeleton-svelte";

  let {
    open,
    title,
    message,
    confirmLabel,
    cancelLabel = "Cancel",
    destructive = true,
    onConfirm,
    onCancel,
  }: {
    open: boolean;
    title: string;
    message: string;
    confirmLabel: string;
    cancelLabel?: string;
    destructive?: boolean;
    onConfirm: () => void;
    onCancel: () => void;
  } = $props();

  const instanceId = $props.id();
  const dialogIds = {
    title: `${instanceId}-title`,
    description: `${instanceId}-description`,
  };

  let cancelButton = $state<HTMLButtonElement | null>(null);
  let renderedTitle = $state("");
  let renderedMessage = $state("");
  let renderedConfirmLabel = $state("Confirm");
  let renderedCancelLabel = $state("Cancel");

  $effect.pre(() => {
    if (!open) return;
    renderedTitle = title;
    renderedMessage = message;
    renderedConfirmLabel = confirmLabel;
    renderedCancelLabel = cancelLabel;
  });

  function handleOpenChange(details: { open: boolean }) {
    if (!details.open) onCancel();
  }
</script>

<Modal
  open={open}
  onOpenChange={handleOpenChange}
  role="alertdialog"
  ids={dialogIds}
  closeOnInteractOutside={false}
  initialFocusEl={() => cancelButton}
  backdropBackground="bg-black/40"
  contentBase="w-full max-w-sm"
>
  {#snippet content()}
    <div class="confirm-dialog">
      <h2 id={dialogIds.title} data-part="title" class="confirm-title">{renderedTitle}</h2>
      <p id={dialogIds.description} data-part="description" class="confirm-message">{renderedMessage}</p>
      <div class="confirm-actions">
        <button
          bind:this={cancelButton}
          type="button"
          class="btn preset-tonal text-sm px-4 py-2"
          onclick={() => onCancel()}
        >{renderedCancelLabel}</button>
        <button
          type="button"
          class={destructive
            ? "btn preset-filled-error-500 text-sm px-4 py-2 font-semibold"
            : "btn preset-filled-primary-500 text-sm px-4 py-2 font-semibold"}
          onclick={() => onConfirm()}
        >{renderedConfirmLabel}</button>
      </div>
    </div>
  {/snippet}
</Modal>

<style>
  .confirm-dialog {
    padding: 18px;
    border: 1px solid var(--modal-border-color);
    border-radius: 7px;
    background: var(--bg-color);
    color: var(--modal-text-color);
    box-shadow: 0 8px 28px rgba(0, 0, 0, 0.35);
  }
  .confirm-title {
    margin: 0 0 8px;
    font-size: 15px;
    font-weight: 650;
  }
  .confirm-message {
    margin: 0;
    font-size: 13px;
    line-height: 1.45;
    opacity: 0.82;
  }
  .confirm-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 18px;
  }
  .confirm-actions button:focus {
    outline: 2px solid var(--color-primary-500, #3b82f6);
    outline-offset: 2px;
  }
</style>
