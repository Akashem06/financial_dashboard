<!--
  @file   +page.svelte
  @brief  Setup page, currency, accounts, connections, file import, categories and backup
  @date   2026-12-19
  @author Aryan Kashem
-->
<script lang="ts">
  import '$lib/panel.css';
  import { onMount } from 'svelte';
  import { getAccounts, getSettings, getCategoryTree, getBudgets, setReportingCurrency, backupLedger, exportLedger } from '$lib/api.js';
  import { loadReport } from '$lib/money.svelte.js';
  import type { Account, AppSettings, Budget, Category } from '$lib/types.js';
  import Accounts from '$lib/setup/Accounts.svelte';
  import Connections from '$lib/setup/Connections.svelte';
  import CsvImport from '$lib/setup/CsvImport.svelte';
  import Categories from '$lib/setup/Categories.svelte';

  let settings = $state<AppSettings | null>(null);
  let accounts = $state<Account[]>([]);
  let categories = $state<Category[]>([]);
  let budgets = $state<Budget[]>([]);
  let error = $state('');
  let saved = $state('');

  async function reload() {
    [settings, accounts, categories, budgets] = await Promise.all([
      getSettings(), getAccounts(), getCategoryTree(), getBudgets(),
    ]);
  }

  async function run(f: () => Promise<unknown>) {
    error = ''; saved = '';
    try { await f(); } catch (e) { error = String(e); }
  }

  onMount(() => run(reload));

  const steps = $derived([
    { label: 'Add your accounts', done: accounts.length > 0 },
    { label: 'Bring in transactions, by syncing or from a file', done: accounts.some(a => a.tx_count > 0) },
    { label: 'Enter one known balance per account', done: accounts.length > 0 && accounts.every(a => a.archived || a.balance_minor !== null || a.tx_count > 0) },
    { label: 'Set a budget or a plan', done: budgets.length > 0 },
  ]);
  /* New ledgers only, a working one does not need the checklist */
  const fresh = $derived(!!settings && !accounts.some(a => a.tx_count > 0));
</script>

<div class="panel">
  <header class="topbar">
    <h1>Setup</h1>
    <p class="sub">Accounts, bank connections, imports, categories and backups</p>
  </header>
  <div class="content">
    {#if error}<p class="err">{error}</p>{/if}
    {#if settings}
      {#if fresh}
        <section class="card">
          <h2>Getting started</h2>
          <ol>{#each steps as s}<li class:done={s.done}>{s.label}{#if s.done} (done){/if}</li>{/each}</ol>
        </section>
      {/if}
      <Accounts {accounts} currencies={settings.currencies} {reload} />
      <Connections secrets={settings.secrets} {reload} />
      <CsvImport {accounts} {reload} />
      <Categories {categories} {budgets} {reload} />

      <section class="card">
        <h2>Currency and backup</h2>
        <p class="hint">Every amount is stored in its own currency. Changing this only changes what totals are shown in. Rates come from the Bank of Canada.</p>
        <div class="row">
          <label>Show totals in
            <select value={settings.reporting_currency}
              onchange={(e) => run(async () => { await setReportingCurrency(e.currentTarget.value); await loadReport(); await reload(); })}>
              {#each settings.reportable as c}<option>{c}</option>{/each}
            </select></label>
          <button class="btn" onclick={() => run(async () => { saved = `Backed up to ${await backupLedger()}`; })}>Back up the ledger</button>
          <button class="btn" onclick={() => run(async () => { saved = `Exported to ${await exportLedger()}`; })}>Export transactions as CSV</button>
        </div>
        {#if saved}<p class="ok" role="status">{saved}</p>{/if}
      </section>
    {:else if !error}
      <p class="empty">Loading…</p>
    {/if}
  </div>
</div>

<style>
  ol { margin: 10px 0 0 18px; font-size: 13px; color: var(--text-1); display: flex; flex-direction: column; gap: 4px; }
  .done { color: var(--text-3); }
</style>
