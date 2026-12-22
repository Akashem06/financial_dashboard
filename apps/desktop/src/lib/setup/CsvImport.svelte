<!--
  @file   CsvImport.svelte
  @brief  Import a bank file, with a column mapping step for banks the app does not know
  @date   2026-12-19
  @author Aryan Kashem
-->
<script lang="ts">
  import { inspectFile, previewCsv, importBytes } from '$lib/api.js';
  import { money } from '$lib/money.svelte.js';
  import type { Account, CsvInspection, CsvMapping, CsvPreview } from '$lib/types.js';

  let { accounts, reload }: { accounts: Account[]; reload: () => Promise<void> } = $props();

  const DATE_FORMATS: [string, string][] = [
    ['%Y-%m-%d', '2026-12-31'], ['%Y/%m/%d', '2026/12/31'], ['%Y%m%d', '20261231'],
    ['%m/%d/%Y', '12/31/2026 (month first)'], ['%d/%m/%Y', '31/12/2026 (day first)'],
    ['%m-%d-%Y', '12-31-2026 (month first)'], ['%d-%m-%Y', '31-12-2026 (day first)'],
    ['%d.%m.%Y', '31.12.2026'], ['%m/%d/%y', '12/31/26 (month first)'], ['%d/%m/%y', '31/12/26 (day first)'],
    ['%d.%m.%y', '31.12.26'], ['%d %b %Y', '31 Dec 2026'], ['%d-%b-%Y', '31-Dec-2026'], ['%b %d, %Y', 'Dec 31, 2026'],
  ];

  let accountId = $state<number | null>(null);
  let fileName = $state('');
  let bytes = $state<number[]>([]);
  let connector = $state<string | null>(null);
  let look = $state<CsvInspection | null>(null);
  let map = $state<CsvMapping | null>(null);
  let profile = $state('');
  let dateChosen = $state(false);
  let preview = $state<CsvPreview | null>(null);
  let previewError = $state('');
  let busy = $state(false);
  let message = $state('');
  let error = $state('');

  const live = $derived(accounts.filter(a => !a.archived));
  const account = $derived(live.find(a => a.id === accountId) ?? null);
  const ready = $derived(
    !!account && !busy && bytes.length > 0 &&
    (!!connector || (!!map && !!preview && !previewError && preview.count > 0
      && preview.errors.length === 0 && dateChosen && !!profile.trim()))
  );

  /* Every mapping change refreshes the preview, a late answer for an old mapping is dropped */
  let turn = 0;
  $effect(() => {
    if (!map) { preview = null; return; }
    const m = $state.snapshot(map) as CsvMapping;
    const mine = ++turn;
    previewCsv($state.snapshot(bytes), m).then(
      p => { if (mine === turn) { preview = p; previewError = ''; } },
      e => { if (mine === turn) { preview = null; previewError = String(e); } },
    );
  });

  function reset() {
    bytes = []; fileName = ''; connector = null; look = null; map = null; preview = null; previewError = '';
  }

  async function pick(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file || !account) return;
    reset(); error = ''; message = '';
    try {
      const data = Array.from(new Uint8Array(await file.arrayBuffer()));
      const seen = await inspectFile(data, account.currency);
      bytes = data;
      fileName = file.name;
      connector = seen.connector;
      look = seen.inspection;
      if (look) {
        map = look.mapping ?? blank(look);
        dateChosen = !look.date_ambiguous;
        profile = account.institution || account.name;
      }
    } catch (err) { error = String(err); }
    input.value = '';
  }

  /** Starting point when nothing could be guessed */
  function blank(l: CsvInspection): CsvMapping {
    return {
      delimiter: ',', skip_lines: 0, has_header: true, header: l.columns, date: 0,
      date_format: '%Y-%m-%d', amount: { mode: 'single', column: 1, out_positive: false },
      decimal_comma: false, description: [Math.min(2, l.columns.length - 1)], balance: null,
      category: null, external_id: null, currency: account?.currency ?? 'CAD',
    };
  }

  function setMode(mode: string) {
    if (!map) return;
    if (mode === 'debit_credit') map.amount = { mode, debit: 1, credit: 2 };
    else if (mode === 'type_column') map.amount = { mode, amount: 1, kind: 2, out_value: 'debit' };
    else map.amount = { mode: 'single', column: 1, out_positive: false };
  }

  async function doImport() {
    if (!account) return;
    busy = true; error = ''; message = '';
    try {
      message = await importBytes(account.id, fileName, $state.snapshot(bytes),
        map ? ($state.snapshot(map) as CsvMapping) : null, map ? profile : null);
      reset();
      await reload();
    } catch (e) { error = String(e); } finally { busy = false; }
  }
</script>

{#snippet column(label: string, get: () => number, set: (v: number) => void)}
  <label>{label}
    <select value={get()} onchange={(e) => set(Number(e.currentTarget.value))}>
      {#each look?.columns ?? [] as c, i}<option value={i}>{c}</option>{/each}
    </select></label>
{/snippet}

<section class="card">
  <h2>Import a file</h2>
  <p class="hint">Pick the account, then a CSV from your bank. Files the app knows import right away. For others you match the columns once and it remembers them.</p>

  <div class="row">
    <label>Account
      <select bind:value={accountId} onchange={reset}>
        <option value={null}>Choose an account</option>
        {#each live as a}<option value={a.id}>{a.name} ({a.currency})</option>{/each}
      </select></label>
    <label>File <input type="file" accept=".csv,.txt,.json" disabled={!account} onchange={pick} /></label>
  </div>

  {#if connector}
    <p class="hint divide">{fileName} is a format the app knows ({connector}).</p>
  {/if}

  {#if look && map}
    <div class="divide">
      <p class="hint">Check the columns for {fileName}. The preview updates as you change them.</p>
      <div class="row">
        {@render column('Date', () => map!.date, v => (map!.date = v))}
        <label>Date looks like
          <select value={dateChosen ? map.date_format : ''} onchange={(e) => { map!.date_format = e.currentTarget.value; dateChosen = true; }}>
            {#if !dateChosen}<option value="" disabled>Day or month first?</option>{/if}
            {#each DATE_FORMATS as [f, eg]}<option value={f}>{eg}</option>{/each}
          </select></label>
        {@render column('Description', () => map!.description[0], v => (map!.description = [v]))}
        <label>Running balance
          <select value={map.balance ?? -1} onchange={(e) => { const v = Number(e.currentTarget.value); map!.balance = v < 0 ? null : v; }}>
            <option value={-1}>None</option>
            {#each look.columns as c, i}<option value={i}>{c}</option>{/each}
          </select></label>
      </div>
      <div class="row">
        <label>Amounts are
          <select value={map.amount.mode} onchange={(e) => setMode(e.currentTarget.value)}>
            <option value="single">in one column</option>
            <option value="debit_credit">in separate out and in columns</option>
            <option value="type_column">in one column, with a debit or credit word</option>
          </select></label>
        {#if map.amount.mode === 'single'}
          {@const a = map.amount}
          {@render column('Amount', () => a.column, v => (a.column = v))}
          <label class="inline"><input type="checkbox" bind:checked={a.out_positive} /> Purchases are shown as positive</label>
        {:else if map.amount.mode === 'debit_credit'}
          {@const a = map.amount}
          {@render column('Money out', () => a.debit, v => (a.debit = v))}
          {@render column('Money in', () => a.credit, v => (a.credit = v))}
        {:else}
          {@const a = map.amount}
          {@render column('Amount', () => a.amount, v => (a.amount = v))}
          {@render column('Debit or credit', () => a.kind, v => (a.kind = v))}
          <label>Word for money out <input bind:value={a.out_value} /></label>
        {/if}
        <label class="inline"><input type="checkbox" bind:checked={map.decimal_comma} /> Decimals use a comma</label>
      </div>

      {#if !dateChosen}<p class="err">These dates fit both day first and month first. Choose one above.</p>{/if}
      {#if previewError}<p class="err">{previewError}</p>{/if}
      {#if preview}
        <div class="scroll pre"><table>
          <thead><tr><th>Date</th><th>Description</th><th class="num">Amount</th></tr></thead>
          <tbody>{#each preview.rows as r}
            <tr><td>{r.date}</td><td>{r.description}</td><td class="num" class:neg={r.amount_minor < 0} class:pos={r.amount_minor > 0}>{money(r.amount_minor, map.currency, true)}</td></tr>
          {/each}</tbody>
        </table></div>
        <p class="hint">{preview.count} transactions, {money(preview.total_out, map.currency, true)} out and {money(preview.total_in, map.currency, true)} in. Purchases should be negative.</p>
        {#if preview.errors.length}
          <p class="err">{preview.errors.length} rows do not fit, so nothing can be imported yet. First one, {preview.errors[0]}</p>
        {/if}
      {/if}
      <div class="row"><label>Remember these columns as <input bind:value={profile} /></label></div>
    </div>
  {/if}

  {#if bytes.length}
    <div class="row divide">
      <button class="btn primary" disabled={!ready} onclick={doImport}>{busy ? 'Importing…' : `Import into ${account?.name ?? 'account'}`}</button>
      <button class="btn" onclick={reset}>Cancel</button>
    </div>
  {/if}
  {#if message}<p class="ok" role="status">{message}</p>{/if}
  {#if error}<p class="err">{error}</p>{/if}
</section>

<style>
  .pre { max-height: 260px; overflow-y: auto; margin-top: 12px; }
</style>
