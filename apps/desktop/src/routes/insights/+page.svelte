<script lang="ts">
  import { onMount } from 'svelte';
  import { money } from '$lib/money.svelte.js';
  import { getSpendingTrend, getIncomeTrend } from '$lib/api.js';
  import type { MonthlySpend, MonthlyIncome } from '$lib/types.js';

  let data: MonthlySpend[] = $state([]);
  let incomeData: MonthlyIncome[] = $state([]);
  let loading = $state(true);
  let error = $state('');

  // ── Derived data ──────────────────────────────────────────────────────────────

  const months = $derived([...new Set(data.map(d => d.month))].sort());

  const monthlyTotals = $derived(
    months.map(m => ({
      month: m,
      total: Math.abs(data.filter(d => d.month === m)
        .reduce((s, d) => s + d.amount_report_minor, 0)),
    }))
  );

  // Rolling 3-month average at each month position
  const rolling3 = $derived(
    monthlyTotals.map((_, i) => {
      const slice = monthlyTotals.slice(Math.max(0, i - 2), i + 1);
      return slice.reduce((s, m) => s + m.total, 0) / slice.length;
    })
  );

  const thisMonthKey  = $derived(months[months.length - 1] ?? '');
  const prevMonthKey  = $derived(months[months.length - 2] ?? '');
  const thisMonthTotal = $derived(monthlyTotals[monthlyTotals.length - 1]?.total ?? 0);
  const prevMonthTotal = $derived(monthlyTotals[monthlyTotals.length - 2]?.total ?? 0);
  const momPct  = $derived(prevMonthTotal > 0 ? ((thisMonthTotal - prevMonthTotal) / prevMonthTotal) * 100 : 0);
  const avg3    = $derived(rolling3[rolling3.length - 1] ?? 0);

  // Savings rate: most recent month with both income and spending
  const savingsRate = $derived.by(() => {
    for (let i = months.length - 1; i >= 0; i--) {
      const m = months[i];
      const inc = incomeData.find(d => d.month === m)?.amount_report_minor ?? 0;
      const spend = Math.abs(monthlyTotals[i]?.total ?? 0);
      if (inc > 0 && spend > 0) {
        return { rate: ((inc - spend) / inc) * 100, month: m };
      }
    }
    return null;
  });

  const categoryDeltas = $derived.by(() => {
    const curr = data.filter(d => d.month === thisMonthKey);
    const prev = data.filter(d => d.month === prevMonthKey);
    const cats = [...new Set([...curr, ...prev].map(d => d.category))];
    return cats
      .map(cat => {
        const c = Math.abs(curr.find(d => d.category === cat)?.amount_report_minor ?? 0);
        const p = Math.abs(prev.find(d => d.category === cat)?.amount_report_minor ?? 0);
        const pct = p > 0 ? ((c - p) / p) * 100 : (c > 0 ? 100 : 0);
        return { category: cat, curr: c, prev: p, pct };
      })
      .filter(d => d.curr > 0)
      .sort((a, b) => b.curr - a.curr);
  });

  // ── SVG chart geometry ────────────────────────────────────────────────────────

  const W = 600, H = 180, PAD_B = 22, PAD_T = 8;
  const chartH = H - PAD_B - PAD_T;

  const chart = $derived.by(() => {
    const n = months.length || 1;
    const slot = W / n;
    const bw = slot * 0.65;
    const incomeByMonth = new Map(incomeData.map(d => [d.month, d.amount_report_minor]));
    const hasIncome = incomeData.length > 0;
    const max = Math.max(
      ...monthlyTotals.map(m => m.total),
      ...(hasIncome ? months.map(m => incomeByMonth.get(m) ?? 0) : []),
      1
    );

    const bars = monthlyTotals.map((m, i) => {
      const inc = incomeByMonth.get(m.month) ?? 0;
      return {
        x: i * slot + slot * 0.175,
        y: PAD_T + chartH * (1 - m.total / max),
        h: chartH * (m.total / max),
        w: bw,
        month: m.month,
        total: m.total,
        incY: inc > 0 ? PAD_T + chartH * (1 - inc / max) : null,
        incH: inc > 0 ? chartH * (inc / max) : 0,
      };
    });

    const rollingLine = rolling3
      .map((avg, i) => `${i * slot + slot * 0.5},${PAD_T + chartH * (1 - avg / max)}`)
      .join(' ');

    const incomeLine = hasIncome
      ? months
          .map((m, i) => {
            const inc = incomeByMonth.get(m) ?? 0;
            if (inc <= 0) return null;
            return `${i * slot + slot * 0.5},${PAD_T + chartH * (1 - inc / max)}`;
          })
          .filter(Boolean)
          .join(' ')
      : '';

    return { bars, rollingLine, incomeLine, hasIncome };
  });

  // ── Helpers ───────────────────────────────────────────────────────────────────

  const CAT_COLORS: Record<string, string> = {
    Groceries:     '#16a34a',
    Restaurants:   '#ea580c',
    Transport:     '#2563eb',
    Shopping:      '#9333ea',
    Subscriptions: '#0891b2',
    Health:        '#dc2626',
    Travel:        '#d97706',
    Rent:          '#475569',
    Education:     '#065f46',
    Fees:          '#78350f',
    Family:        '#be185d',
    Other:         '#6b7280',
    Uncategorized: '#a8a29e',
  };
  const catColor = (c: string) => CAT_COLORS[c] ?? '#c96b08';

  function monthLabel(ym: string): string {
    const [y, m] = ym.split('-');
    return new Date(+y, +m - 1).toLocaleDateString('en-CA', { month: 'short' });
  }

  function fmtPct(p: number): string {
    return (p > 0 ? '+' : '') + p.toFixed(0) + '%';
  }

  // ── Load ──────────────────────────────────────────────────────────────────────

  onMount(async () => {
    try {
      const end = new Date();
      const start = new Date(end.getFullYear(), end.getMonth() - 11, 1);
      const fmt = (d: Date) => d.toISOString().slice(0, 10);
      const [a, b] = await Promise.all([
        getSpendingTrend(fmt(start), fmt(end)),
        getIncomeTrend(fmt(start), fmt(end)),
      ]);
      data = a;
      incomeData = b;
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  });
</script>

<div class="page">

  <div class="topbar">
    <div>
      <h1>Insights</h1>
      <p class="sub">Last 12 months · spending only · transfers excluded</p>
    </div>
  </div>

  {#if loading}
    <div class="empty">Loading…</div>

  {:else if error}
    <div class="empty err">{error}</div>

  {:else if months.length === 0}
    <div class="empty">No spending data yet. Import transactions to see insights.</div>

  {:else}

    <!-- Stat row -->
    <div class="stats-row">
      <div class="stat-card">
        <div class="stat-label">This month</div>
        <div class="stat-value">{money(thisMonthTotal)}</div>
      </div>
      <div class="stat-card" class:up={momPct > 5} class:down={momPct < -5}>
        <div class="stat-label">vs last month</div>
        <div class="stat-value">
          {#if Math.abs(momPct) < 5}—
          {:else if momPct > 0}▲ {fmtPct(momPct)}
          {:else}▼ {fmtPct(momPct)}{/if}
        </div>
      </div>
      <div class="stat-card">
        <div class="stat-label">3-month avg</div>
        <div class="stat-value">{money(avg3)}<span class="per">/mo</span></div>
      </div>
      <div class="stat-card"
           class:down={savingsRate !== null && savingsRate.rate >= 20}
           class:up={savingsRate !== null && savingsRate.rate < 0}>
        <div class="stat-label">Savings rate</div>
        <div class="stat-value">
          {#if savingsRate === null}
            <span class="neutral-val">—</span>
          {:else}
            {savingsRate.rate.toFixed(0)}%
          {/if}
        </div>
        {#if savingsRate}
          <div class="stat-hint">{savingsRate.month}</div>
        {/if}
      </div>
    </div>

    <!-- Trend chart -->
    <div class="card">
      <div class="card-head">
        <span class="card-title">Monthly spending</span>
        <span class="legend">
          <span class="leg-bar">█</span> spending &nbsp;
          <span class="leg-line">╌╌</span> 3-mo avg
          {#if chart.hasIncome}&nbsp; <span class="leg-income">╌╌</span> income{/if}
        </span>
      </div>
      <svg viewBox="0 0 {W} {H}" class="chart">
        {#each chart.bars as bar}
          {#if bar.incY !== null}
            <rect x={bar.x} y={bar.incY} width={bar.w} height={bar.incH}
                  fill="var(--pos)" opacity="0.15" rx="2" />
          {/if}
          <rect x={bar.x} y={bar.y} width={bar.w} height={bar.h}
                fill="var(--accent)" opacity="0.7" rx="2" />
          <text x={bar.x + bar.w / 2} y={H - 4}
                text-anchor="middle" class="clabel">{monthLabel(bar.month)}</text>
        {/each}
        {#if chart.rollingLine}
          <polyline points={chart.rollingLine} fill="none"
                    stroke="var(--text-2)" stroke-width="1.5"
                    stroke-dasharray="5 3" opacity="0.55" />
        {/if}
        {#if chart.incomeLine}
          <polyline points={chart.incomeLine} fill="none"
                    stroke="var(--pos)" stroke-width="1.5"
                    stroke-dasharray="4 3" opacity="0.7" />
        {/if}
      </svg>
    </div>

    <!-- Category trends -->
    <div class="card">
      <div class="card-head">
        <span class="card-title">Category trends</span>
        <span class="card-sub">this month vs last</span>
      </div>
      <div class="cat-list">
        {#each categoryDeltas as row}
          {@const barPct = thisMonthTotal > 0 ? (row.curr / thisMonthTotal) * 100 : 0}
          <div class="cat-row">
            <div class="cat-name">{row.category}</div>
            <div class="cat-track">
              <div class="cat-fill" style="width:{barPct}%;background:{catColor(row.category)}"></div>
            </div>
            <div class="cat-amt">{money(row.curr)}</div>
            <div class="cat-delta"
                 class:up={row.pct > 5}
                 class:down={row.pct < -5}>
              {#if Math.abs(row.pct) < 5}
                <span class="neutral">—</span>
              {:else if row.pct > 0}
                ▲ {fmtPct(row.pct)}
              {:else}
                ▼ {fmtPct(row.pct)}
              {/if}
            </div>
          </div>
        {/each}
      </div>
    </div>

  {/if}
</div>

<style>
  .page  { display: flex; flex-direction: column; gap: 16px; padding: 28px 32px; overflow-y: auto; height: 100%; }

  .topbar { display: flex; align-items: flex-start; justify-content: space-between; }
  h1  { font-size: 1.35rem; font-weight: 700; color: var(--text-1); margin: 0 0 2px; }
  .sub { font-size: 0.8rem; color: var(--text-3); margin: 0; }

  .empty { color: var(--text-3); font-size: 0.9rem; padding: 48px 0; text-align: center; }
  .empty.err { color: var(--neg); }

  /* Stat row */
  .stats-row { display: grid; grid-template-columns: repeat(4, 1fr); gap: 12px; }
  .stat-card {
    background: var(--surface); border: 1px solid var(--border);
    border-radius: var(--r); padding: 18px 20px;
    box-shadow: var(--shadow);
  }
  .stat-label { font-size: 0.75rem; color: var(--text-3); text-transform: uppercase; letter-spacing: .04em; margin-bottom: 6px; }
  .stat-value { font-size: 1.5rem; font-weight: 700; color: var(--text-1); font-family: 'JetBrains Mono', monospace; font-variant-numeric: tabular-nums; letter-spacing: -0.03em; }
  .stat-value .per { font-size: 0.85rem; font-weight: 400; color: var(--text-3); }
  .stat-card.up   .stat-value { color: var(--neg); }
  .stat-card.down .stat-value { color: var(--pos); }
  .stat-hint { font-size: 0.72rem; color: var(--text-3); margin-top: 2px; }
  .neutral-val { color: var(--text-3); }

  /* Cards */
  .card {
    background: var(--surface); border: 1px solid var(--border);
    border-radius: var(--r); padding: 20px 24px;
    box-shadow: var(--shadow);
  }
  .card-head { display: flex; align-items: baseline; gap: 10px; margin-bottom: 16px; }
  .card-title { font-size: 0.85rem; font-weight: 600; color: var(--text-1); text-transform: uppercase; letter-spacing: .04em; }
  .card-sub { font-size: 0.78rem; color: var(--text-3); }

  /* Chart */
  .chart { width: 100%; display: block; }
  :global(.clabel) { font-size: 9px; fill: var(--text-3); font-family: system-ui, sans-serif; }
  .legend { margin-left: auto; font-size: 0.75rem; color: var(--text-3); }
  .leg-bar { color: var(--accent); }
  .leg-line { letter-spacing: -1px; }
  .leg-income { letter-spacing: -1px; color: var(--pos); }

  /* Category list */
  .cat-list { display: flex; flex-direction: column; gap: 10px; }
  .cat-row { display: grid; grid-template-columns: 130px 1fr 72px 72px; align-items: center; gap: 12px; }
  .cat-name { font-size: 0.85rem; color: var(--text-2); }
  .cat-track { height: 6px; background: var(--border); border-radius: 3px; overflow: hidden; }
  .cat-fill  { height: 100%; border-radius: 3px; transition: width 0.3s ease; }
  .cat-amt   { font-size: 0.85rem; font-weight: 600; color: var(--text-1); text-align: right; }
  .cat-delta { font-size: 0.8rem; text-align: right; color: var(--text-3); font-variant-numeric: tabular-nums; }
  .cat-delta.up   { color: var(--neg); }
  .cat-delta.down { color: var(--pos); }
  .neutral { color: var(--text-3); }

</style>
