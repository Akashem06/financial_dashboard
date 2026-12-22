<script lang="ts">
  import { onMount } from 'svelte';
  import { amount } from '$lib/money.svelte.js';
  import { getTransactions, getCategories, setTransactionCategory, getReviewQueue, labelMerchant } from '$lib/api.js';
  import type { TxnRow, ReviewGroup } from '$lib/types.js';
  import type { CategoryItem } from '$lib/api.js';

  const PAGE_SIZE = 50;

  let rows       = $state<TxnRow[]>([]);
  let categories = $state<CategoryItem[]>([]);
  let total      = $state(0);
  let page       = $state(0);
  let search     = $state('');
  let loading    = $state(true);
  let editingId  = $state<number | null>(null);
  let view       = $state<'all' | 'review'>('all');
  let queue      = $state<ReviewGroup[]>([]);
  let busyKey    = $state<string | null>(null);
  let searchTimer: ReturnType<typeof setTimeout>;

  async function load(p: number, q: string) {
    loading = true;
    try {
      const data = await getTransactions({ limit: PAGE_SIZE + 1, offset: p * PAGE_SIZE, search: q || undefined });
      total = p * PAGE_SIZE + data.length;
      rows = data.slice(0, PAGE_SIZE);
    } finally {
      loading = false;
    }
  }

  async function loadQueue() {
    queue = await getReviewQueue();
  }

  onMount(async () => {
    [categories] = await Promise.all([getCategories(), load(0, ''), loadQueue()]);
  });

  const reviewRows = $derived(queue.reduce((n, g) => n + g.tx_count, 0));

  /* One label can recategorize other rows of the same merchant, so reload both views */
  async function refreshAll() {
    await Promise.all([load(page, search), loadQueue()]);
  }

  async function labelGroup(g: ReviewGroup, name: string | null) {
    if (!name) return;
    busyKey = g.merchant_key;
    try {
      await labelMerchant(g.merchant_key, name);
      await refreshAll();
    } catch (e) {
      console.error('[transactions] label merchant failed:', e);
      alert(`Failed to label merchant: ${e}`);
    } finally {
      busyKey = null;
    }
  }

  /** Short provenance tag for an auto-categorized row */
  function sourceTag(t: TxnRow): string | null {
    switch (t.category_source) {
      case 'learned':    return `learned ${Math.round((t.category_confidence ?? 0) * 100)}%`;
      case 'memory':     return 'remembered';
      case 'source_map': return 'auto';
      case 'refund':     return 'refund';
      default:           return null;
    }
  }

  function onSearch() {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => { page = 0; load(0, search); }, 300);
  }

  function prev() { page--; load(page, search); }
  function next() { page++; load(page, search); }

  const hasMore = $derived(total > (page + 1) * PAGE_SIZE);

  async function pickCategory(txn: TxnRow, name: string | null) {
    editingId = null;
    if (name === txn.category) return;
    try {
      await setTransactionCategory(txn.id, name);
      await refreshAll();
    } catch (e) {
      console.error('[transactions] set category failed:', e);
      alert(`Failed to save category: ${e}`);
    }
  }

  function fmt(minor: number, currency: string): string {
    return `${currency} ${amount(minor, currency, true)}`;
  }

  // Group categories by kind for the optgroup
  const expenseCategories  = $derived(categories.filter(c => c.kind === 'expense'));
  const incomeCategories   = $derived(categories.filter(c => c.kind === 'income'));
  const transferCategories = $derived(categories.filter(c => c.kind === 'transfer'));
</script>

<svelte:window onkeydown={(e) => { if (e.key === 'Escape') editingId = null; }} />

<div class="page">
  <header class="topbar">
    <div>
      <h1 class="page-title">Transactions</h1>
      <p class="page-sub">{loading ? '…' : `${rows.length} shown · page ${page + 1}`}</p>
    </div>
    <div class="toggle">
      <button class:active={view === 'all'} onclick={() => view = 'all'}>All</button>
      <button class:active={view === 'review'} onclick={() => view = 'review'}>
        Needs review{#if reviewRows > 0}<span class="count">{reviewRows}</span>{/if}
      </button>
    </div>
    <input
      class="search"
      class:hidden={view === 'review'}
      bind:value={search}
      oninput={onSearch}
      placeholder="Search description, account, category…"
    />
  </header>

  <div class="content">
    {#if view === 'review'}
    <div class="card">
      {#if queue.length === 0}
        <p class="empty">Nothing to review. Every transaction has a category.</p>
      {:else}
        <p class="hint">Grouped by merchant. Labeling a group also teaches future rows from that merchant.</p>
        <ul class="groups">
          {#each queue as g (g.merchant_key)}
            <li class="group" class:busy={busyKey === g.merchant_key}>
              <div class="g-main">
                <div class="g-title">{g.merchant_key || '(no merchant)'} <span class="g-count">{g.tx_count} row{g.tx_count === 1 ? '' : 's'}</span></div>
                <div class="g-sample" title={g.sample_description}>{g.sample_description}</div>
                <div class="g-meta">
                  {g.first_date === g.last_date ? g.first_date : `${g.first_date} to ${g.last_date}`} · {g.accounts}
                  {#if g.source_category}· {g.source_category}{/if}
                </div>
              </div>
              <div class="g-actions">
                {#if g.suggested_category}
                  <button class="accept" disabled={busyKey !== null} onclick={() => labelGroup(g, g.suggested_category)}>
                    {g.suggested_category} <span class="conf">{Math.round((g.confidence ?? 0) * 100)}%</span>
                  </button>
                {/if}
                <select
                  class="cat-select"
                  disabled={busyKey !== null}
                  value=""
                  onchange={(e) => labelGroup(g, (e.currentTarget as HTMLSelectElement).value || null)}
                >
                  <option value="">Pick category…</option>
                  {#each categories as c}<option value={c.name}>{c.name}</option>{/each}
                </select>
              </div>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
    {:else}
    <div class="card">
      <table class="table">
        <thead>
          <tr>
            <th>Date</th>
            <th>Description</th>
            <th>Account</th>
            <th>Category</th>
            <th class="r">Amount</th>
          </tr>
        </thead>
        <tbody>
          {#if loading}
            <tr><td colspan="5" class="empty">Loading…</td></tr>
          {:else if rows.length === 0}
            <tr><td colspan="5" class="empty">No transactions found.</td></tr>
          {:else}
            {#each rows as t (t.id)}
              <tr>
                <td class="date">{t.posted_date}</td>
                <td class="desc" title={t.description_raw}>{t.description_raw}</td>
                <td class="meta">{t.account_name}</td>
                <td class="cat-cell">
                  {#if editingId === t.id}
                    <select
                      class="cat-select"
                      value={t.category ?? ''}
                      onchange={(e) => pickCategory(t, (e.currentTarget as HTMLSelectElement).value || null)}
                      onblur={() => editingId = null}
                    >
                      <option value="">— uncategorized</option>
                      {#if expenseCategories.length}
                        <optgroup label="Expenses">
                          {#each expenseCategories as c}<option value={c.name}>{c.name}</option>{/each}
                        </optgroup>
                      {/if}
                      {#if incomeCategories.length}
                        <optgroup label="Income">
                          {#each incomeCategories as c}<option value={c.name}>{c.name}</option>{/each}
                        </optgroup>
                      {/if}
                      {#if transferCategories.length}
                        <optgroup label="Transfers">
                          {#each transferCategories as c}<option value={c.name}>{c.name}</option>{/each}
                        </optgroup>
                      {/if}
                    </select>
                  {:else}
                    <!-- svelte-ignore a11y_click_events_have_key_events a11y_no_static_element_interactions -->
                    <span
                      class="badge"
                      class:uncategorized={!t.category}
                      onclick={() => editingId = t.id}
                      title="Click to change category"
                    >
                      {t.category ?? (t.suggested_category ? `${t.suggested_category}?` : '+ categorize')}
                    </span>
                    {#if sourceTag(t)}<span class="src">{sourceTag(t)}</span>{/if}
                  {/if}
                </td>
                <td class="r amt {t.amount_minor >= 0 ? 'pos' : 'neg'}">
                  {t.amount_minor >= 0 ? '+' : '−'} {fmt(t.amount_minor, t.currency)}
                </td>
              </tr>
            {/each}
          {/if}
        </tbody>
      </table>

      <div class="pagination">
        <button onclick={prev} disabled={page === 0}>← Prev</button>
        <span>Page {page + 1}</span>
        <button onclick={next} disabled={!hasMore}>Next →</button>
      </div>
    </div>
    {/if}
  </div>
</div>

<style>
  .page { display: flex; flex-direction: column; height: 100%; overflow: hidden; }
  .topbar { display: flex; align-items: center; justify-content: space-between; padding: 20px 28px; background: var(--surface); border-bottom: 1px solid var(--border); flex-shrink: 0; }
  .page-title { font-size: 20px; font-weight: 700; }
  .page-sub { font-size: 12px; color: var(--text-3); margin-top: 1px; }
  .search { padding: 8px 14px; border: 1px solid var(--border); border-radius: var(--r-sm); background: var(--surface-2); font-size: 13px; width: 280px; outline: none; }
  .search:focus { border-color: var(--accent); }

  .content { flex: 1; overflow-y: auto; padding: 24px 28px; }
  .card { background: var(--surface); border-radius: var(--r); padding: 22px 24px; box-shadow: var(--shadow); }

  .table { width: 100%; border-collapse: collapse; }
  .table th { text-align: left; font-size: 11px; text-transform: uppercase; letter-spacing: 1px; color: var(--text-3); font-weight: 600; padding: 0 0 12px; border-bottom: 1px solid var(--border); }
  .table th.r, .table td.r { text-align: right; }
  .table td { padding: 10px 0; border-bottom: 1px solid var(--border-2); font-size: 13px; vertical-align: middle; }
  .table tr:last-child td { border-bottom: none; }
  .date { color: var(--text-3); white-space: nowrap; padding-right: 16px; }
  .desc { max-width: 300px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .meta { color: var(--text-3); white-space: nowrap; padding: 0 16px; font-size: 12px; }

  .cat-cell { white-space: nowrap; padding-right: 12px; }

  .badge {
    background: var(--surface-2);
    border: 1px solid var(--border);
    color: var(--text-2);
    font-size: 11px;
    padding: 2px 8px;
    border-radius: 4px;
    white-space: nowrap;
    cursor: pointer;
    display: inline-block;
    transition: border-color 0.1s;
  }
  .badge:hover { border-color: var(--accent); color: var(--accent); }
  .badge.uncategorized {
    color: var(--accent);
    border-color: color-mix(in srgb, var(--accent) 40%, transparent);
    background: color-mix(in srgb, var(--accent) 8%, transparent);
    font-weight: 500;
  }

  .cat-select {
    font-size: 12px;
    padding: 2px 6px;
    border: 1px solid var(--accent);
    border-radius: 4px;
    background: var(--surface);
    color: var(--text-1);
    outline: none;
    max-width: 160px;
  }

  .amt { font-weight: 600; white-space: nowrap; }
  .pos { color: var(--pos); }
  .neg { color: var(--neg); }
  .empty { text-align: center; color: var(--text-3); padding: 32px 0; }

  .pagination { display: flex; align-items: center; justify-content: center; gap: 20px; margin-top: 20px; padding-top: 16px; border-top: 1px solid var(--border); }
  .pagination button { padding: 7px 16px; border: 1px solid var(--border); border-radius: var(--r-sm); background: var(--surface); font-size: 13px; font-weight: 500; cursor: pointer; color: var(--text-2); }
  .pagination button:hover:not(:disabled) { border-color: var(--accent); color: var(--accent); }
  .pagination button:disabled { opacity: 0.35; cursor: default; }
  .pagination span { font-size: 13px; color: var(--text-3); }

  .topbar { gap: 16px; }
  .hidden { visibility: hidden; }
  .toggle { display: flex; border: 1px solid var(--border); border-radius: var(--r-sm); overflow: hidden; margin-left: auto; }
  .toggle button { padding: 7px 14px; background: var(--surface); border: none; font-size: 13px; color: var(--text-2); cursor: pointer; display: flex; align-items: center; gap: 6px; }
  .toggle button + button { border-left: 1px solid var(--border); }
  .toggle button.active { background: var(--surface-2); color: var(--text-1); font-weight: 600; }
  .count { background: var(--accent); color: var(--surface); font-size: 11px; border-radius: 9px; padding: 0 6px; font-weight: 600; }

  .src { font-size: 10px; color: var(--text-3); margin-left: 6px; }

  .hint { font-size: 12px; color: var(--text-3); margin-bottom: 12px; }
  .groups { list-style: none; margin: 0; padding: 0; }
  .group { display: flex; align-items: center; gap: 16px; padding: 12px 0; border-bottom: 1px solid var(--border-2); }
  .group:last-child { border-bottom: none; }
  .group.busy { opacity: 0.5; }
  .g-main { flex: 1; min-width: 0; }
  .g-title { font-size: 14px; font-weight: 600; text-transform: capitalize; }
  .g-count { font-size: 11px; font-weight: 500; color: var(--text-3); margin-left: 6px; text-transform: none; }
  .g-sample { font-size: 12px; color: var(--text-2); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; margin-top: 2px; }
  .g-meta { font-size: 11px; color: var(--text-3); margin-top: 2px; }
  .g-actions { display: flex; align-items: center; gap: 8px; flex-shrink: 0; }
  .accept { padding: 4px 10px; border: 1px solid var(--accent); border-radius: 4px; background: color-mix(in srgb, var(--accent) 8%, transparent); color: var(--accent); font-size: 12px; font-weight: 600; cursor: pointer; }
  .accept:disabled, .cat-select:disabled { opacity: 0.5; cursor: default; }
  .conf { font-weight: 400; opacity: 0.8; margin-left: 2px; }
</style>
