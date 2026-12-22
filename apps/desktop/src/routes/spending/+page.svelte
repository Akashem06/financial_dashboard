<script lang="ts">
  import { onMount } from 'svelte';
  import { amount, digits, report } from '$lib/money.svelte.js';
  import { getSpending, getTransactions, monthRange, allTimeRange } from '$lib/api.js';
  import type { CategorySpend, TxnRow } from '$lib/types.js';

  const CATEGORY_COLORS: Record<string, string> = {
    Restaurants: '#f59e0b', Groceries: '#10b981', Transport: '#3b82f6',
    Shopping: '#8b5cf6', Subscriptions: '#6366f1', Health: '#ec4899',
    Travel: '#14b8a6', Education: '#f97316', Rent: '#ef4444',
    Income: '#22c55e', Investment: '#0ea5e9', Family: '#a78bfa',
    Fees: '#94a3b8', Transfer: '#d1d5db', Other: '#9ca3af',
  };
  function colorFor(cat: string): string { return CATEGORY_COLORS[cat] ?? '#9ca3af'; }

  // ── Lifestyle filter ──────────────────────────────────────────────────────────
  const LIFESTYLE = new Set(['Rent', 'Groceries', 'Restaurants', 'Transport', 'Subscriptions', 'Health']);
  type ViewMode = 'lifestyle' | 'full';
  let view = $state<ViewMode>('lifestyle');

  // ── Currency ──────────────────────────────────────────────────────────────────
  let chosen = $state<string | null>(null);
  const displayCurrency = $derived(chosen ?? report.currency);
  /* Reporting currency first, then the others the ledger uses */
  const currencies = $derived([
    report.currency, ...Object.keys(report.rates).filter(c => c !== report.currency),
  ]);

  /** Reporting amount in the chosen currency at today's rate */
  function fmt(report_minor: number): string {
    const rate = report.rates[displayCurrency] ?? 1;
    const minor = (report_minor / rate) * 10 ** (digits(displayCurrency) - digits(report.currency));
    return amount(minor, displayCurrency);
  }

  // ── Period picker ─────────────────────────────────────────────────────────────
  const now = new Date();
  type Period = { label: string; start: string; end: string; kind: 'month' | 'year' | 'all' };

  function buildPeriods(): Period[] {
    const periods: Period[] = [];
    for (let i = 0; i < 14; i++) {
      const d = new Date(now.getFullYear(), now.getMonth() - i, 1);
      const range = monthRange(d.getFullYear(), d.getMonth() + 1);
      periods.push({ label: d.toLocaleDateString('en-CA', { month: 'short', year: 'numeric' }), kind: 'month', ...range });
    }
    for (const y of [now.getFullYear(), now.getFullYear() - 1]) {
      periods.push({ label: String(y), kind: 'year', start: `${y}-01-01`, end: `${y}-12-31` });
    }
    periods.push({ label: 'All time', kind: 'all', ...allTimeRange() });
    return periods;
  }

  const periods = buildPeriods();
  const monthPeriods = periods.filter(p => p.kind === 'month');
  const otherPeriods = periods.filter(p => p.kind !== 'month');
  let activePeriod = $state<Period>(periods[0]);
  let rows = $state<CategorySpend[]>([]);
  let trendData = $state<{ label: string; rows: CategorySpend[] }[]>([]);
  let loading = $state(true);
  let trendReady = $state(false);

  async function loadPeriod(p: Period) {
    loading = true;
    try { rows = await getSpending(p.start, p.end); }
    finally { loading = false; }
  }

  onMount(async () => {
    const trendMonths = monthPeriods.slice(0, 6).reverse();
    const [, ...trendResults] = await Promise.all([
      loadPeriod(activePeriod),
      ...trendMonths.map(p => getSpending(p.start, p.end)),
    ]);
    trendData = trendMonths.map((p, i) => ({ label: p.label.slice(0, 3), rows: trendResults[i] }));
    trendReady = true;
  });

  let mounted = $state(false);
  $effect(() => {
    if (!mounted) { mounted = true; return; }
    loadPeriod(activePeriod);
  });

  // ── Derived display data ──────────────────────────────────────────────────────
  const visibleRows = $derived(
    view === 'lifestyle' ? rows.filter(r => LIFESTYLE.has(r.category)) : rows
  );
  const total = $derived(visibleRows.reduce((s, r) => s + r.amount_report_minor, 0));
  const fullTotal = $derived(rows.reduce((s, r) => s + r.amount_report_minor, 0));
  const maxAmt = $derived(Math.max(...visibleRows.map(r => r.amount_report_minor), 1));
  const sorted = $derived([...visibleRows].sort((a, b) => b.amount_report_minor - a.amount_report_minor));

  const trendTotals = $derived(trendData.map(m => ({
    label: m.label,
    total: (view === 'lifestyle'
      ? m.rows.filter(r => LIFESTYLE.has(r.category))
      : m.rows
    ).reduce((s, r) => s + r.amount_report_minor, 0),
  })));
  const trendMax = $derived(Math.max(...trendTotals.map(m => m.total), 1));

  // Lifestyle vs full difference for the current period
  const extraSpend = $derived(fullTotal - total);

  // ── Drilldown ─────────────────────────────────────────────────────────────────
  let drillCategory = $state<string | null>(null);
  let drillRows = $state<TxnRow[]>([]);
  let drillLoading = $state(false);

  async function openDrill(cat: string) {
    drillCategory = cat;
    drillLoading = true;
    drillRows = await getTransactions({ limit: 100, offset: 0, category: cat, start: activePeriod.start, end: activePeriod.end });
    drillLoading = false;
  }
  function closeDrill() { drillCategory = null; }

  $effect(() => {
    const p = activePeriod;
    if (drillCategory) openDrill(drillCategory);
  });
</script>

<div class="page">
  <header class="topbar">
    <div>
      <h1 class="page-title">Spending</h1>
      <p class="page-sub">{activePeriod.label}</p>
    </div>
    <div class="period-switcher">
      <div class="period-group">
        {#each otherPeriods as p}
          <button class="period" class:on={activePeriod.label === p.label} onclick={() => { activePeriod = p; }}>
            {p.label}
          </button>
        {/each}
      </div>
      <div class="period-group months">
        {#each monthPeriods as p}
          <button class="period" class:on={activePeriod.label === p.label} onclick={() => { activePeriod = p; }}>
            {p.label}
          </button>
        {/each}
      </div>
    </div>
  </header>

  <!-- View + Currency controls -->
  <div class="controls-bar">
    <div class="tab-group">
      <button class="tab" class:on={view === 'lifestyle'} onclick={() => view = 'lifestyle'}>
        Lifestyle
      </button>
      <button class="tab" class:on={view === 'full'} onclick={() => view = 'full'}>
        Full
      </button>
    </div>
    {#if view === 'lifestyle' && extraSpend > 0}
      <span class="extra-hint">+ {displayCurrency} {fmt(extraSpend)} outside lifestyle not shown</span>
    {/if}
    <div class="currency-group">
      {#each currencies as c}
        <button class="tab" class:on={displayCurrency === c} onclick={() => chosen = c}>{c}</button>
      {/each}
    </div>
  </div>

  <div class="content">
    <!-- Summary stats -->
    <div class="stats-row">
      <div class="stat">
        <span class="stat-label">{view === 'lifestyle' ? 'Lifestyle cost' : 'Total spent'}</span>
        <span class="stat-val">{displayCurrency} {fmt(total)}</span>
      </div>
      <div class="stat">
        <span class="stat-label">Categories</span>
        <span class="stat-val">{visibleRows.length}</span>
      </div>
      <div class="stat">
        <span class="stat-label">Biggest category</span>
        <span class="stat-val">{sorted[0]?.category ?? '—'}</span>
      </div>
    </div>

    {#if loading}
      <p class="loading">Loading…</p>
    {:else}
      <div class="grid-2">
        <!-- Category bars -->
        <div class="card">
          <div class="card-head">
            <span class="card-title">By category</span>
            <span class="card-meta">{displayCurrency} · {activePeriod.label}</span>
          </div>
          {#if sorted.length === 0}
            <p class="empty">No spending data for this period.</p>
          {:else}
            <div class="bar-chart">
              {#each sorted as s}
                <button
                  class="bar-row"
                  class:active={drillCategory === s.category}
                  onclick={() => drillCategory === s.category ? closeDrill() : openDrill(s.category)}
                >
                  <span class="bar-label">{s.category}</span>
                  <div class="bar-track">
                    <div class="bar-fill" style="width:{(s.amount_report_minor / maxAmt) * 100}%; background:{colorFor(s.category)}"></div>
                  </div>
                  <span class="bar-pct">{total > 0 ? Math.round((s.amount_report_minor / total) * 100) : 0}%</span>
                  <span class="bar-amt">{displayCurrency} {fmt(s.amount_report_minor)}</span>
                  <span class="bar-arrow">{drillCategory === s.category ? '▲' : '▼'}</span>
                </button>
                {#if drillCategory === s.category}
                  <div class="drill-panel">
                    {#if drillLoading}
                      <p class="drill-empty">Loading…</p>
                    {:else if drillRows.length === 0}
                      <p class="drill-empty">No transactions found.</p>
                    {:else}
                      {#each drillRows as t}
                        <div class="drill-row">
                          <span class="drill-date">{t.posted_date}</span>
                          <span class="drill-desc">{t.description_raw}</span>
                          <span class="drill-acct">{t.account_name}</span>
                          <span class="drill-amt {t.amount_minor >= 0 ? 'pos' : 'neg'}">
                            {t.amount_minor < 0 ? '−' : '+'}{t.currency} {(Math.abs(t.amount_minor)/100).toFixed(2)}
                          </span>
                        </div>
                      {/each}
                    {/if}
                  </div>
                {/if}
              {/each}
              <div class="bar-total">
                <span>{view === 'lifestyle' ? 'Lifestyle total' : 'Total'}</span>
                <span></span><span></span>
                <span class="bar-total-num">{displayCurrency} {fmt(total)}</span>
                <span></span>
              </div>
            </div>
          {/if}
        </div>

        <!-- Trend -->
        <div class="card">
          <div class="card-head">
            <span class="card-title">Month over month</span>
            <span class="card-meta">{view === 'lifestyle' ? 'lifestyle only' : 'all categories'} · {displayCurrency}</span>
          </div>
          <div class="trend-chart">
            {#each trendTotals as m, i}
              <div class="trend-col">
                <span class="trend-amt">{displayCurrency} {fmt(m.total)}</span>
                <div class="trend-bar-wrap">
                  <div class="trend-bar" class:current={i === trendTotals.length - 1}
                    style="height:{Math.round((m.total / trendMax) * 100)}%"></div>
                </div>
                <span class="trend-label">{m.label}</span>
              </div>
            {/each}
          </div>
        </div>
      </div>
    {/if}
  </div>
</div>

<style>
  .page { display: flex; flex-direction: column; height: 100%; overflow: hidden; }
  .topbar { display: flex; align-items: center; justify-content: space-between; padding: 20px 28px; background: var(--surface); border-bottom: 1px solid var(--border); flex-shrink: 0; }
  .page-title { font-size: 20px; font-weight: 700; }
  .page-sub   { font-size: 12px; color: var(--text-3); margin-top: 1px; }

  .controls-bar { display: flex; align-items: center; gap: 12px; padding: 10px 28px; background: var(--surface); border-bottom: 1px solid var(--border); flex-shrink: 0; }
  .extra-hint { font-size: 11px; color: var(--text-3); flex: 1; }
  .currency-group { display: flex; gap: 4px; margin-left: auto; }

  .tab-group, .currency-group { display: flex; gap: 4px; }
  .tab { padding: 5px 12px; border-radius: var(--r-sm); border: 1px solid var(--border); background: var(--surface); color: var(--text-2); font-size: 12px; font-weight: 500; cursor: pointer; transition: all .12s; }
  .tab:hover { border-color: var(--accent); color: var(--accent); }
  .tab.on { background: var(--accent); border-color: var(--accent); color: #fff; }

  .period-switcher { display: flex; flex-direction: column; align-items: flex-end; gap: 6px; }
  .period-group { display: flex; gap: 4px; flex-wrap: wrap; justify-content: flex-end; }
  .period-group.months { max-width: 480px; }
  .period { padding: 5px 10px; border-radius: var(--r-sm); border: 1px solid var(--border); background: var(--surface); color: var(--text-2); font-size: 11.5px; font-weight: 500; transition: all .12s; cursor: pointer; }
  .period:hover { border-color: var(--accent); color: var(--accent); }
  .period.on { background: var(--accent); border-color: var(--accent); color: #fff; }

  .loading { color: var(--text-3); padding: 40px 0; text-align: center; }
  .empty { color: var(--text-3); font-size: 13px; padding: 20px 0; }
  .content { flex: 1; overflow-y: auto; padding: 24px 28px; display: flex; flex-direction: column; gap: 20px; }

  .stats-row { display: grid; grid-template-columns: repeat(3, 1fr); gap: 16px; }
  .stat { background: var(--surface); border-radius: var(--r); padding: 18px 20px; box-shadow: var(--shadow); display: flex; flex-direction: column; gap: 6px; }
  .stat-label { font-size: 11px; text-transform: uppercase; letter-spacing: 1px; color: var(--text-3); font-weight: 500; }
  .stat-val { font-size: 22px; font-weight: 700; }

  .grid-2 { display: grid; grid-template-columns: 1fr 1fr; gap: 20px; }
  .card { background: var(--surface); border-radius: var(--r); padding: 22px 24px; box-shadow: var(--shadow); }
  .card-head { display: flex; justify-content: space-between; align-items: center; margin-bottom: 20px; }
  .card-title { font-size: 14px; font-weight: 600; }
  .card-meta  { font-size: 12px; color: var(--text-3); }

  .bar-chart { display: flex; flex-direction: column; gap: 4px; }
  .bar-row { display: grid; grid-template-columns: 120px 1fr 44px 90px 20px; align-items: center; gap: 12px; padding: 6px 8px; border-radius: 6px; cursor: pointer; border: none; background: transparent; width: 100%; text-align: left; transition: background .1s; }
  .bar-row:hover { background: var(--surface-2); }
  .bar-row.active { background: var(--accent-bg); }
  .bar-label { font-size: 13px; color: var(--text-2); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .bar-track { background: var(--border-2); height: 8px; border-radius: 4px; overflow: hidden; }
  .bar-fill  { height: 8px; border-radius: 4px; transition: width .35s ease; }
  .bar-pct   { font-size: 12px; color: var(--text-3); text-align: right; }
  .bar-amt   { font-size: 13px; font-weight: 500; text-align: right; }
  .bar-arrow { font-size: 9px; color: var(--text-3); text-align: center; }
  .bar-total { display: grid; grid-template-columns: 120px 1fr 44px 90px 20px; gap: 12px; border-top: 1px solid var(--border); padding: 10px 8px 2px; margin-top: 4px; font-size: 13px; font-weight: 600; }
  .bar-total-num { text-align: right; }

  .drill-panel { background: var(--surface-2); border-radius: 8px; margin: 2px 0 8px; padding: 10px 14px; display: flex; flex-direction: column; }
  .drill-row { display: grid; grid-template-columns: 90px 1fr 120px 110px; gap: 10px; align-items: center; padding: 6px 0; border-bottom: 1px solid var(--border-2); font-size: 12px; }
  .drill-row:last-child { border-bottom: none; }
  .drill-date { color: var(--text-3); white-space: nowrap; }
  .drill-desc { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .drill-acct { color: var(--text-3); font-size: 11px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .drill-amt  { font-weight: 600; text-align: right; white-space: nowrap; }
  .drill-empty { color: var(--text-3); font-size: 12px; padding: 8px 0; text-align: center; }
  .pos { color: var(--pos); }
  .neg { color: var(--neg); }

  .trend-chart { display: flex; gap: 10px; align-items: flex-end; height: 180px; padding-bottom: 24px; }
  .trend-col { flex: 1; display: flex; flex-direction: column; align-items: center; height: 100%; }
  .trend-amt { font-size: 10px; color: var(--text-3); margin-bottom: 6px; white-space: nowrap; }
  .trend-bar-wrap { flex: 1; width: 100%; display: flex; align-items: flex-end; }
  .trend-bar { width: 100%; background: var(--border); border-radius: 4px 4px 0 0; min-height: 4px; transition: height .3s ease; }
  .trend-bar.current { background: var(--accent); }
  .trend-label { font-size: 11px; color: var(--text-3); margin-top: 6px; }
</style>
