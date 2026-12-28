<script lang="ts">
  import { onMount, tick } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { Store } from "@tauri-apps/plugin-store";
  import { selectedDevice, programmer, favorites, toggleFavorite } from "../stores/device";
  import CustomChipEditor from "./CustomChipEditor.svelte";
  import { customChipIdPrompt } from "../stores/operations";
  import {
    boundaryIndex,
    buildNavSequence,
    moveIndex,
    navIndexOf,
    navIndexOfName,
    type NavSection,
  } from "../deviceNav";

  interface SearchResult {
    name: string;
    manufacturer: string;
    custom?: boolean;
    custom_override?: boolean;
  }

  interface SpiAutodetectResult {
    jedec_id: number;
    matches: SearchResult[];
  }

  // Per-favorite availability for the connected programmer's device list.
  interface FavoriteStatus {
    name: string;
    available: boolean;
  }
  let favStatus = $state<Record<string, FavoriteStatus>>({});

  let searchQuery = $state("");
  let results = $state<SearchResult[]>([]);
  let page = $state(0);
  let selectedName = $state<string | null>(null);
  let selectedInfo = $state<any>(null);
  let viewMode = $state<"paginated" | "scroll">("paginated");
  const PAGE_SIZE = 12;
  let store: Store | null = null;

  // SPI flash autodetect state
  let autodetecting = $state(false);
  let autodetectResults = $state<SearchResult[] | null>(null);
  let autodetectJedecId = $state<string | null>(null);
  let autodetectError = $state<string | null>(null);
  let showCustomEditor = $state(false);
  let customEditorSeed = $state("");

  function openCustomEditor(seed = "") {
    customEditorSeed = seed.trim();
    showCustomEditor = true;
  }

  // Autodetect is supported on TL866A, TL866CS, TL866II+, T48, and T76.
  // T56 still needs a protocol implementation.
  let autodetectSupported = $derived(
    $programmer !== null && $programmer.model !== "T56"
  );

  // Live search: debounce + race-condition guard.
  // A monotonic counter tags each request; only the latest response is kept.
  let searchSeq = 0;
  let debounceTimer: ReturnType<typeof setTimeout> | null = null;

  // Favorites section collapse state — persisted to localStorage.
  const FAV_COLLAPSED_KEY = "minipro_device_favorites_collapsed";

  function loadFavCollapsed(): boolean {
    return localStorage.getItem(FAV_COLLAPSED_KEY) === "true";
  }

  let favoritesCollapsed = $state<boolean>(loadFavCollapsed());

  $effect(() => {
    localStorage.setItem(FAV_COLLAPSED_KEY, String(favoritesCollapsed));
  });

  // (RW) ↔ (TEST) sibling hint: battery-backed NVRAM entries have a
  // powered-test twin and vice versa, but the convention is opaque —
  // users pick whichever matches the pinout and get the wrong access
  // profile. Derive the sibling name by swapping the qualifier token
  // inside every parenthesized group (covers comma-alias rows and
  // voltage-suffixed qualifiers like (RW3.3V)/(TEST3.3V)), then offer a
  // one-click switch when the sibling resolves on this programmer.
  const QUALIFIER_RE = /\((RW|TEST)/g;

  function deriveSibling(name: string): string | null {
    if (!/\((RW|TEST)/.test(name)) return null;
    return name.replace(QUALIFIER_RE, (_m, q) => `(${q === "RW" ? "TEST" : "RW"}`);
  }

  // Which access profile the selected name carries (first qualifier wins —
  // database rows never mix families within one name string).
  let qualifierKind = $derived.by((): "rw" | "test" | null => {
    const m = selectedInfo?.name.match(/\((RW|TEST)/);
    return m ? (m[1] === "RW" ? "rw" : "test") : null;
  });

  // Resolved sibling entry name, null when it doesn't exist on this model.
  let siblingName = $state<string | null>(null);
  $effect(() => {
    const info = selectedInfo;
    siblingName = null;
    const candidate = info ? deriveSibling(info.name) : null;
    if (!candidate) return;
    let cancelled = false;
    invoke<FavoriteStatus[]>("check_favorite_devices", { names: [candidate] })
      .then((list) => {
        if (!cancelled && list[0]?.available) siblingName = candidate;
      })
      .catch(() => {});
    return () => { cancelled = true; };
  });

  // Favorite devices (sorted by name) for the pinned favorites section.
  // Favorites whose exact name doesn't exist in the connected programmer's
  // device list are hidden — database sections use different naming (e.g.
  // bare "PIC16F628A" under TL866A vs "PIC16F628A@DIP18" under T76), so a
  // favorite saved under one model may not resolve under another.
  let favoriteItems = $derived(
    [...$favorites]
      .filter((f) => favStatus[f.name]?.available !== false)
      .sort((a, b) => a.name.localeCompare(b.name))
  );

  // Reactive set of favorite names for O(1) lookup in templates.
  let favNames = $derived(new Set($favorites.map((f) => f.name)));

  // Re-check favorites against all models' device lists whenever favorites
  // or the connected programmer change.
  $effect(() => {
    const favs = $favorites;
    void $programmer; // dependency: re-check on model change
    if (favs.length === 0) {
      favStatus = {};
      return;
    }
    let cancelled = false;
    invoke<FavoriteStatus[]>("check_favorite_devices", {
      names: favs.map((f) => f.name),
    })
      .then((list) => {
        if (cancelled) return;
        const map: Record<string, FavoriteStatus> = {};
        for (const s of list) map[s.name] = s;
        favStatus = map;
      })
      .catch(() => {
        if (!cancelled) favStatus = {};
      });
    return () => {
      cancelled = true;
    };
  });

  async function doSearch(query: string) {
    const trimmed = query.trim();
    if (trimmed.length < 2) {
      results = [];
      page = 0;
      return;
    }
    // Clear autodetect results when user starts searching
    if (autodetectResults !== null) clearAutoDetect();
    const seq = ++searchSeq;
    const r = await invoke<SearchResult[]>("search_devices", { query: trimmed });
    // Discard stale responses (user typed more characters since this request).
    if (seq !== searchSeq) return;
    results = r;
    page = 0;
    // Don't clear selectedName/selectedInfo here — the selection should
    // persist across searches. If the selected device is still in the
    // results, it stays highlighted; if not, it's simply not visible.
    // Clearing them here caused the selection to be lost when the
    // $selectedDevice → searchQuery sync effect triggered a re-search.
  }

  // Debounced live search: fires 200ms after the user stops typing.
  $effect(() => {
    const query = searchQuery;
    if (debounceTimer) clearTimeout(debounceTimer);
    debounceTimer = setTimeout(() => doSearch(query), 200);
    return () => { if (debounceTimer) clearTimeout(debounceTimer); };
  });

  async function onSearch() {
    // Immediate search (Enter key bypasses the debounce).
    if (debounceTimer) clearTimeout(debounceTimer);
    await doSearch(searchQuery);
  }

  async function doAutoDetect(idType: number) {
    autodetecting = true;
    autodetectResults = null;
    autodetectJedecId = null;
    autodetectError = null;
    try {
      const result = await invoke<SpiAutodetectResult>("do_spi_autodetect", { idType });
      autodetectJedecId = "0x" + result.jedec_id.toString(16).toUpperCase().padStart(4, "0");
      autodetectResults = result.matches;
    } catch (e: any) {
      autodetectError = String(e?.message ?? e);
    } finally {
      autodetecting = false;
    }
  }

  function clearAutoDetect() {
    autodetectResults = null;
    autodetectJedecId = null;
    autodetectError = null;
  }

  function goPrev() { if (page > 0) page--; }
  function goNext() {
    const maxPage = Math.ceil(results.length / PAGE_SIZE) - 1;
    if (page < maxPage) page++;
  }

  onMount(async () => {
    store = await Store.load("settings.json");
    const saved = await store.get<string>("deviceViewMode");
    if (saved === "scroll" || saved === "paginated") {
      viewMode = saved;
    }
  });

  async function toggleView() {
    viewMode = viewMode === "paginated" ? "scroll" : "paginated";
    page = 0;
    if (store) {
      await store.set("deviceViewMode", viewMode);
      await store.save();
    }
  }

  // Dirty-loss guard (Phase 1b): every selection change routes through the
  // host's gate, which confirms first when a dirty config working image
  // would be destroyed. Without the prop the component is standalone and
  // selection happens immediately.
  let { guardSelectionChange }: { guardSelectionChange?: (action: () => void) => void } = $props();

  function guard(action: () => void) {
    if (guardSelectionChange) guardSelectionChange(action);
    else action();
  }

  // Monotonic guard against out-of-order invoke responses: arrow-key
  // auto-repeat fires selections faster than the backend answers them,
  // and a late response must not overwrite the info of a newer selection
  // (panels would show device A's data while device B is highlighted).
  let selectSeq = 0;

  function onSelect(name: string) {
    guard(() => void doSelect(name));
  }

  async function doSelect(name: string) {
    const seq = ++selectSeq;
    selectedName = name;
    const info = await invoke<any>("select_device", { name });
    if (seq !== selectSeq) return;
    selectedInfo = info;
    // Mark as already synced so the $selectedDevice effect below does not
    // overwrite searchQuery with the full device name — that would re-run
    // the search and collapse the results list to just the selection.
    lastSyncedDevice = name;
    selectedDevice.set(selectedInfo);
  }

  function onDeselect() {
    guard(doDeselect);
  }

  function doDeselect() {
    selectSeq++; // invalidate any in-flight select
    selectedName = null;
    selectedInfo = null;
    selectedDevice.set(null);
  }

  // Sync local state when selectedDevice changes externally (e.g. from
  // IdentifyResults selecting a device). When the selection came from outside
  // (selectedName doesn't match the store), also search for the device name so
  // it appears in the list and is visible to the user.
  //
  // Only reacts to $selectedDevice changes — NOT to selectedName changes
  // caused by doSearch clearing it. Without this guard, pasting into the
  // search field triggers doSearch → selectedName=null → this effect
  // re-runs → searchQuery reverted to the old device name.
  let lastSyncedDevice: string | null = null;
  $effect(() => {
    const dev = $selectedDevice;
    if (dev) {
      if (lastSyncedDevice !== dev.name) {
        lastSyncedDevice = dev.name;
        selectedName = dev.name;
        selectedInfo = dev;
        searchQuery = dev.name;
      }
    } else {
      lastSyncedDevice = null;
      selectedName = null;
      selectedInfo = null;
    }
  });

  let start = $derived(page * PAGE_SIZE);
  let pageItems = $derived(results.slice(start, start + PAGE_SIZE));
  let totalPages = $derived(Math.max(1, Math.ceil(results.length / PAGE_SIZE)));
  let displayItems = $derived(viewMode === "paginated" ? pageItems : results);

  // ── Keyboard navigation ────────────────────────────────────────────────
  // Single-select listbox semantics: arrow keys move the SELECTION itself
  // (not just a cursor — click already selects in one step, so keyboard
  // does too) and the browser scrolls the focused row into view as a
  // consequence. The sequence is the visual row order across all three
  // sections; see deviceNav.ts for the pure movement rules.
  let listEl: HTMLDivElement | null = null;

  let navSeq = $derived(
    buildNavSequence(
      (autodetectResults ?? []).map((r) => r.name),
      favoritesCollapsed ? [] : favoriteItems.map((f) => f.name),
      results.map((r) => r.name),
    )
  );

  interface RowRef {
    el: HTMLElement;
    section: string;
    name: string;
  }

  function rowEntries(): RowRef[] {
    if (!listEl) return [];
    return Array.from(listEl.querySelectorAll<HTMLElement>("[data-device-row]")).map((el) => ({
      el,
      section: el.dataset.deviceSection ?? "",
      name: el.dataset.deviceName ?? "",
    }));
  }

  // Current position in the sequence: the focused row wins (it is where
  // the user's keys are), then the visible selected row, else "nowhere".
  function navPos(): number {
    const ae = document.activeElement as HTMLElement | null;
    if (ae?.dataset?.deviceRow !== undefined) {
      const i = navIndexOf(navSeq, ae.dataset.deviceSection as NavSection, ae.dataset.deviceName ?? "");
      if (i >= 0) return i;
    }
    if (selectedName) {
      const i = navIndexOfName(navSeq, selectedName);
      if (i >= 0) return i;
    }
    return -1;
  }

  // Focus ordering under key-repeat: several navSelect calls overlap in
  // flight, and only the newest may move focus (selection ordering is
  // guarded separately in onSelect). Without this, rapid arrows could end
  // with focus stranded one row behind the actual selection.
  let navRun = 0;

  async function navSelect(index: number) {
    const entry = navSeq[index];
    if (!entry) return;
    const run = ++navRun;
    // Paginated mode: crossing a page boundary flips the page first so
    // navigation never dead-ends at the edge of the visible slice.
    if (entry.section === "res" && viewMode === "paginated" && entry.resIndex !== undefined) {
      const needed = Math.floor(entry.resIndex / PAGE_SIZE);
      if (needed !== page) {
        page = needed;
        await tick();
      }
    }
    if (selectedName !== entry.name) void onSelect(entry.name);
    await tick();
    if (run !== navRun) return;
    const match = rowEntries().find((r) => r.section === entry.section && r.name === entry.name);
    match?.el.focus();
  }

  async function navMove(delta: 1 | -1) {
    if (navSeq.length === 0) return;
    await navSelect(moveIndex(navSeq.length, navPos(), delta));
  }

  async function navBoundary(end: boolean) {
    await navSelect(boundaryIndex(navSeq.length, end));
  }

  function onRowKeydown(e: KeyboardEvent) {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      void navMove(1);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      void navMove(-1);
    } else if (e.key === "Home") {
      e.preventDefault();
      void navBoundary(false);
    } else if (e.key === "End") {
      e.preventDefault();
      void navBoundary(true);
    } else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      const name = (e.currentTarget as HTMLElement).dataset.deviceName ?? "";
      // Select-only: with selection-follows-arrows, Enter on the row you
      // navigated to would otherwise DESELECT it — punishing the confirm
      // habit. Deselection stays available on the footer's Clear button.
      if (name && selectedName !== name) void onSelect(name);
    }
  }

  function onSearchInputKeydown(e: KeyboardEvent) {
    if (e.key === "Enter") {
      onSearch();
    } else if (e.key === "ArrowDown") {
      // Combobox-style entry into the list: move relative to the selected
      // row when it is visible, else land on the first row.
      e.preventDefault();
      void navMove(1);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      void navMove(-1);
    }
  }
</script>

<div class="card preset-filled-surface-100-900 border border-surface-200-800 flex flex-col h-full">
  <header class="p-3 border-b border-surface-200-800">
    <h3 class="text-sm font-semibold mb-2">Device Selector</h3>
    <input
      type="text"
      bind:value={searchQuery}
      placeholder="Search devices..."
      class="w-full rounded border border-gray-300 dark:border-slate-600 bg-white dark:bg-slate-800 text-surface-950-50 px-3 py-2 focus:outline-none focus:ring-2 focus:ring-blue-500"
      onkeydown={onSearchInputKeydown}
    />
    <div class="flex justify-end mt-1">
      <button
        class="text-xs px-2 py-0.5 opacity-70 hover:opacity-100 border border-surface-200-800 rounded hover:bg-surface-200-800 transition-colors"
        onclick={() => openCustomEditor(searchQuery)}
        title="Create or manage user-defined chip entries"
      >+ Custom</button>
    </div>
    {#if autodetectSupported}
      <div class="flex items-center gap-2 mt-2">
        <span class="text-xs opacity-60">SPI Auto Detect:</span>
        <button
          class="btn preset-tonal text-xs px-2 py-1"
          onclick={() => doAutoDetect(0)}
          disabled={autodetecting}
          title="Detect 8-pin SPI flash (25xx)"
        >
          {autodetecting ? "..." : "8-pin"}
        </button>
        <button
          class="btn preset-tonal text-xs px-2 py-1"
          onclick={() => doAutoDetect(1)}
          disabled={autodetecting}
          title="Detect 16-pin SPI flash (25xx)"
        >
          {autodetecting ? "..." : "16-pin"}
        </button>
      </div>
    {/if}
  </header>

  <div class="flex-1 overflow-auto p-2" bind:this={listEl}>
    {#if $customChipIdPrompt}
      <div class="mb-2 rounded border px-2 py-2 text-xs" style="background: var(--caution-bg); border-color: var(--caution-border); color: var(--caution-text);">
        <div>Chip ID mismatch with no database match. If this is a compatible second-source part, create a custom entry and test carefully.</div>
        <div class="mt-1 flex gap-2">
          <button class="text-primary-500 hover:underline" onclick={() => { openCustomEditor($customChipIdPrompt ?? ""); customChipIdPrompt.set(null); }}>Create custom entry</button>
          <button class="opacity-70 hover:opacity-100" onclick={() => customChipIdPrompt.set(null)}>Dismiss</button>
        </div>
      </div>
    {/if}
    {#if autodetectResults !== null || autodetectError !== null}
      <div class="mb-3">
        <div class="flex items-center justify-between mb-1">
          <span class="text-xs font-semibold opacity-70 uppercase tracking-wide">
            {#if autodetectError}
              Error
            {:else if autodetectResults && autodetectResults.length > 0}
              JEDEC ID: {autodetectJedecId} · {autodetectResults.length} match(es)
            {:else if autodetectJedecId === "0x0000"}
              No SPI chip detected
            {:else}
              No device found (JEDEC ID: {autodetectJedecId})
            {/if}
          </span>
          <button class="text-xs opacity-60 hover:opacity-100" onclick={clearAutoDetect}>Clear</button>
        </div>
        {#if autodetectError}
          <p class="text-xs text-red-500 px-1">{autodetectError}</p>
        {:else if autodetectResults && autodetectResults.length > 0}
          <ul class="divide-y divide-surface-200-800" role="listbox" aria-label="Autodetect matches">
            {#each autodetectResults as item}
              <li role="presentation">{@render starRow(item.name, "auto", item.manufacturer, item.custom ?? false, item.custom_override ?? false)}</li>
            {/each}
          </ul>
        {:else if autodetectJedecId === "0x0000"}
          <p class="text-xs opacity-50 px-1">Make sure a 25xx SPI flash is inserted in the ZIF socket.</p>
        {:else}
          <div class="px-1 space-y-1">
            <p class="text-xs opacity-50">Try the other pin count option.</p>
            <button class="text-xs text-primary-500 hover:underline" onclick={() => openCustomEditor(searchQuery)}>
              No matching device? Add a custom entry
            </button>
          </div>
        {/if}
      </div>
    {/if}

    {#snippet starRow(name: string, section: string, manufacturer?: string, custom = false, customOverride = false)}
      <div
        class={`w-full text-left py-2 px-3 transition-colors flex items-center gap-2 ${selectedName === name ? 'bg-primary-500/10 border-l-4 border-primary-500' : 'hover:bg-surface-200-800 border-l-4 border-transparent'}`}
        role="option"
        aria-selected={selectedName === name}
        data-device-row
        data-device-section={section}
        data-device-name={name}
        tabindex={selectedName === name ? 0 : -1}
        onclick={() => selectedName === name ? onDeselect() : onSelect(name)}
        onkeydown={onRowKeydown}
      >
        <button
          class="shrink-0 rounded p-0.5 hover:bg-surface-200-800"
          onclick={(e) => { e.stopPropagation(); toggleFavorite(name, manufacturer); }}
          aria-label={favNames.has(name) ? 'Unfavorite' : 'Favorite'}
          title={favNames.has(name) ? 'Remove from favorites' : 'Add to favorites'}
        >
          <svg
            class="h-4 w-4 transition-colors"
            class:fill-yellow-400={favNames.has(name)}
            class:text-yellow-400={favNames.has(name)}
            class:fill-transparent={!favNames.has(name)}
            class:text-gray-400={!favNames.has(name)}
            viewBox="0 0 24 24"
            stroke="currentColor"
            stroke-width="2"
          >
            <path
              stroke-linecap="round"
              stroke-linejoin="round"
              d="M11.049 2.927c.3-.921 1.603-.921 1.902 0l1.519 4.674a1 1 0 00.95.69h4.915c.969 0 1.371 1.24.588 1.81l-3.976 2.888a1 1 0 00-.363 1.118l1.518 4.674c.3.922-.755 1.688-1.538 1.118l-3.976-2.888a1 1 0 00-1.176 0l-3.976 2.888c-.783.57-1.838-.197-1.538-1.118l1.518-4.674a1 1 0 00-.363-1.118l-3.976-2.888c-.784-.57-.38-1.81.588-1.81h4.914a1 1 0 00.951-.69l1.519-4.674z"
            />
          </svg>
        </button>
        <span
          class={`text-sm flex-1 ${selectedName === name ? 'font-semibold' : ''} ${custom ? (customOverride ? 'text-amber-600 dark:text-amber-400' : 'text-emerald-600 dark:text-emerald-400') : ''}`}
          title={custom ? (customOverride ? 'User-defined override of a built-in entry' : 'User-defined custom entry') : undefined}
        >{name}</span>
        {#if manufacturer}
          <span class="text-xs opacity-60 truncate max-w-[120px]">{manufacturer}</span>
        {/if}
      </div>
    {/snippet}

    {#if favoriteItems.length > 0}
      <div class="mb-2">
        <button
          class="w-full flex items-center gap-1 text-xs font-semibold opacity-70 uppercase tracking-wide py-1 px-1 hover:opacity-100 transition-opacity"
          onclick={() => favoritesCollapsed = !favoritesCollapsed}
          aria-expanded={!favoritesCollapsed}
        >
          <svg class="h-3 w-3 transition-transform" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2" style={favoritesCollapsed ? '' : 'transform: rotate(90deg)'}>
            <path stroke-linecap="round" stroke-linejoin="round" d="M9 5l7 7-7 7" />
          </svg>
          Favorites ({favoriteItems.length})
        </button>
        {#if !favoritesCollapsed}
          <ul class="divide-y divide-surface-200-800" role="listbox" aria-label="Favorites">
            {#each favoriteItems as fav}
              <li role="presentation">{@render starRow(fav.name, "fav", fav.manufacturer || undefined)}</li>
            {/each}
          </ul>
        {/if}
      </div>
    {/if}

    {#if results.length === 0}
      {#if searchQuery.trim().length > 0 && searchQuery.trim().length < 2}
        <p class="text-sm opacity-50 text-center py-8">Keep typing...</p>
      {:else if searchQuery.trim().length >= 2}
        <div class="text-center py-8 space-y-2">
          <p class="text-sm opacity-50">No results found.</p>
          <button class="btn preset-tonal text-xs px-3 py-1" onclick={() => openCustomEditor(searchQuery)}>
            Try adding '{searchQuery.trim()}' as a custom entry
          </button>
        </div>
      {:else if favoriteItems.length === 0}
        <p class="text-sm opacity-50 text-center py-8">Start typing to search devices...</p>
      {/if}
    {:else}
      <div class="text-xs opacity-60 mb-1 flex justify-between items-center">
        <span>{results.length} total</span>
        <div class="flex items-center gap-2">
          {#if viewMode === "paginated"}
            <span>Page {page + 1} / {totalPages}</span>
          {/if}
          <button
            class="btn preset-tonal text-xs px-2 py-0.5"
            onclick={toggleView}
            title={viewMode === "paginated" ? "Switch to scroll view" : "Switch to paginated view"}
          >
            {viewMode === "paginated" ? "Scroll" : "Paginate"}
          </button>
        </div>
      </div>
      <ul class="divide-y divide-surface-200-800" role="listbox" aria-label="Device search results">
        {#each displayItems as item}
          <li role="presentation">{@render starRow(item.name, "res", item.manufacturer, item.custom ?? false, item.custom_override ?? false)}</li>
        {/each}
      </ul>
      {#if viewMode === "paginated" && results.length > PAGE_SIZE}
        <div class="flex justify-between mt-2">
          <button class="btn preset-tonal text-xs px-2" onclick={goPrev} disabled={page === 0}>Prev</button>
          <button class="btn preset-tonal text-xs px-2" onclick={goNext} disabled={page + 1 >= totalPages}>Next</button>
        </div>
      {/if}
    {/if}
  </div>

  {#if selectedInfo}
    {@const codeKb = selectedInfo.code_memory_size > 0 ? (selectedInfo.code_memory_size / 1024).toFixed(1) + " KB" : "—"}
    {@const dataKb = selectedInfo.data_memory_size > 0 ? (selectedInfo.data_memory_size / 1024).toFixed(1) + " KB" : "—"}
    <footer class="p-3 border-t border-surface-200-800 space-y-1">
      <div class="flex items-center justify-between">
        <span class="text-xs font-semibold opacity-70 uppercase tracking-wide">Selected Device</span>
        <button class="text-xs opacity-60 hover:opacity-100" onclick={onDeselect}>Clear</button>
      </div>
      <div class="flex items-center justify-between">
        <span class="font-semibold text-sm">{selectedInfo.name}</span>
      </div>
      {#if selectedInfo.custom}
        <div class="text-xs {selectedInfo.custom_override ? 'text-amber-600 dark:text-amber-400' : 'text-emerald-600 dark:text-emerald-400'} flex items-center justify-between">
          <span>{selectedInfo.custom_override ? 'User-defined override' : 'User-defined entry'}</span>
          <button class="text-primary-500 hover:underline" onclick={() => openCustomEditor(selectedInfo.name)}>Edit</button>
        </div>
      {/if}
      <div class="text-xs">{selectedInfo.manufacturer} · {selectedInfo.chip_type} · {selectedInfo.package_type} · {selectedInfo.pin_count} pins</div>
      <div class="text-xs">
        VPP: {selectedInfo.voltages.vpp === "—" || selectedInfo.voltages.vpp === "?" ? selectedInfo.voltages.vpp : `${selectedInfo.voltages.vpp}V`} · VDD: {selectedInfo.voltages.vdd === "—" || selectedInfo.voltages.vdd === "?" ? selectedInfo.voltages.vdd : `${selectedInfo.voltages.vdd}V`} · VCC: {selectedInfo.voltages.vcc === "—" || selectedInfo.voltages.vcc === "?" ? selectedInfo.voltages.vcc : `${selectedInfo.voltages.vcc}V`}
      </div>
      <div class="text-xs">
        Code: {codeKb} · Data: {dataKb}
        {#if selectedInfo.can_erase}<span class="ml-1 opacity-60">· Erasable</span>{/if}
        {#if selectedInfo.has_chip_id}<span class="ml-1 opacity-60">· Chip ID</span>{/if}
      </div>
      {#if qualifierKind}
        <div class="text-xs opacity-80 pt-1 border-t border-surface-200-800">
          {#if qualifierKind === "rw"}
            Battery-backed NVRAM profile — needs a live backup cell.
            Dead or removed cell? Test the raw SRAM array via the (TEST) entry.
          {:else}
            Powered test profile — the chip loses its contents when power
            drops, so a standalone read shows only the power-on signature.
            Live backup cell? The (RW) entry is the better choice.
          {/if}
          {#if siblingName}
            <button
              class="btn preset-tonal text-xs px-2 py-0.5 mt-1"
              title={siblingName}
              onclick={() => onSelect(siblingName!)}
            >
              Switch to ({qualifierKind === "rw" ? "TEST" : "RW"}) entry
            </button>
          {/if}
        </div>
      {/if}
    </footer>
  {/if}

  {#if showCustomEditor}
    <CustomChipEditor initialName={customEditorSeed} onClose={() => { showCustomEditor = false; void doSearch(searchQuery); }} />
  {/if}
</div>
