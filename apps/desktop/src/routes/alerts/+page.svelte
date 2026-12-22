<script lang="ts">
  /* Inbox for alert checks, plus push channels and thresholds */
  import { onMount } from 'svelte';
  import {
    getAlerts, ackAlert, snoozeAlert, runAlertChecks, getAlertChannels, saveAlertChannel,
    deleteAlertChannel, testAlertChannel, getAlertConfig, setAlertConfig, alertsChanged,
  } from '$lib/api';
  import type { StoredAlert, AlertChannel, AlertConfig, Severity } from '$lib/types';

  let alerts = $state<StoredAlert[]>([]);
  let showAll = $state(false);
  let channels = $state<AlertChannel[]>([]);
  let config = $state<AlertConfig | null>(null);
  let status = $state('');
  let error = $state('');
  let busy = $state(false);

  /* New channel form */
  let form = $state({
    name: '', kind: 'ntfy' as 'ntfy' | 'webhook', url: '', token: '', format: 'generic',
    min_severity: 'warn' as Severity, full: false,
  });

  const KIND_LABEL: Record<string, string> = {
    budget_pace: 'Budget', low_balance: 'Balance', unusual_charge: 'Unusual charge',
    duplicate_charge: 'Duplicate', recurring_charge: 'Subscription', stale_account: 'Sync',
    reconciliation_gap: 'Data gap', runway: 'Cash', review_backlog: 'Review',
  };

  /* Numeric thresholds shown in the UI, lists and maps stay in `fin alerts config` */
  const FIELDS: { key: keyof AlertConfig; label: string; hint: string }[] = [
    { key: 'budget_warn_pct', label: 'Budget warning at', hint: '% of the month' },
    { key: 'runway_months', label: 'Cash runway', hint: 'months of typical spending to keep' },
    { key: 'stale_days', label: 'Stale after', hint: 'days without a sync' },
    { key: 'review_backlog', label: 'Review backlog at', hint: 'uncategorized rows' },
    { key: 'lookback_days', label: 'Look back', hint: 'days for charge checks' },
    { key: 'unusual_z', label: 'Unusual above z', hint: '3.5 is the usual cutoff' },
  ];

  async function load() {
    try {
      [alerts, channels, config] = await Promise.all([getAlerts(showAll), getAlertChannels(), getAlertConfig()]);
    } catch (e) {
      error = String(e);
    }
  }

  async function act(fn: () => Promise<unknown>, done = '') {
    busy = true;
    error = '';
    status = '';
    try {
      await fn();
      if (done) status = done;
      await load();
      alertsChanged();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function checkNow() {
    await act(async () => {
      const r = await runAlertChecks();
      const pushed = r.delivery.sent ? `, pushed ${r.delivery.sent}` : '';
      const failed = r.errors.length ? `, ${r.errors.length} check(s) failed` : '';
      status = `${r.new.length} new${pushed}${failed}`;
    });
  }

  function addChannel() {
    const config = form.kind === 'ntfy'
      ? { url: form.url, token: form.token || null }
      : { url: form.url, format: form.format };
    const ch: AlertChannel = {
      id: 0, name: form.name.trim(), kind: form.kind, config,
      min_severity: form.min_severity, detail: form.full ? 'full' : 'title', enabled: true,
    };
    act(() => saveAlertChannel(ch), `Saved ${ch.name}`).then(() => {
      if (!error) form = { ...form, name: '', url: '', token: '' };
    });
  }

  function when(ts: string): string {
    return ts.slice(0, 10);
  }

  onMount(load);
</script>

<div class="page">
  <div class="topbar">
    <div>
      <h1 class="page-title">Inbox</h1>
      <div class="page-sub">Checks run after every sync. Dismissed alerts never come back.</div>
    </div>
    <div class="toggle">
      <button class:active={!showAll} onclick={() => { showAll = false; load(); }}>Open</button>
      <button class:active={showAll} onclick={() => { showAll = true; load(); }}>All</button>
    </div>
    <button class="btn primary" disabled={busy} onclick={checkNow}>Check now</button>
  </div>

  <div class="content">
    {#if error}<div class="err">{error}</div>{/if}
    {#if status}<div class="status">{status}</div>{/if}

    <div class="card">
      <div class="card-head">
        <h2>{showAll ? 'All alerts' : 'Open alerts'} <span class="n">{alerts.length}</span></h2>
        {#if !showAll && alerts.length > 1}
          <button class="btn ghost" disabled={busy} onclick={() => act(() => ackAlert(null), 'Dismissed all')}>Dismiss all</button>
        {/if}
      </div>
      {#if alerts.length === 0}
        <p class="empty">{error ? 'Could not load alerts.' : 'Nothing needs you right now.'}</p>
      {:else}
        <ul class="alerts">
          {#each alerts as a (a.id)}
            <li class="alert sev-{a.severity}" class:done={a.acked_at}>
              <div class="a-main">
                <div class="a-title">{a.title}</div>
                <div class="a-body">{a.body}</div>
                <div class="a-meta">
                  {KIND_LABEL[a.kind] ?? a.kind} · {when(a.created_at)}
                  {#if a.acked_at} · dismissed{/if}
                  {#if a.snoozed_until && !a.acked_at} · snoozed to {a.snoozed_until}{/if}
                </div>
              </div>
              {#if !a.acked_at}
                <div class="a-actions">
                  <button class="btn ghost" disabled={busy} onclick={() => act(() => snoozeAlert(a.id, 7))}>Snooze 7d</button>
                  <button class="btn" disabled={busy} onclick={() => act(() => ackAlert(a.id))}>Dismiss</button>
                </div>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </div>

    <div class="card">
      <div class="card-head"><h2>Push channels</h2></div>
      <p class="hint">
        ntfy sends to your phone (install the ntfy app and subscribe to a hard-to-guess topic).
        Webhooks cover Discord, Slack and Home Assistant. Title only keeps amounts and merchants
        off your lock screen, the detail stays here.
      </p>
      {#if channels.length}
        <ul class="channels">
          {#each channels as c (c.id)}
            <li class="channel" class:off={!c.enabled}>
              <div class="a-main">
                <div class="a-title">{c.name} <span class="tag">{c.kind}</span></div>
                <div class="a-meta">{c.config.url} · {c.min_severity} and up · {c.detail === 'full' ? 'full detail' : 'title only'}</div>
              </div>
              <div class="a-actions">
                <button class="btn ghost" disabled={busy} onclick={() => act(() => testAlertChannel(c.name), `Test sent to ${c.name}`)}>Test</button>
                <button class="btn ghost" disabled={busy} onclick={() => act(() => saveAlertChannel({ ...c, enabled: !c.enabled }))}>{c.enabled ? 'Turn off' : 'Turn on'}</button>
                <button class="btn ghost danger" disabled={busy} onclick={() => act(() => deleteAlertChannel(c.name), `Removed ${c.name}`)}>Remove</button>
              </div>
            </li>
          {/each}
        </ul>
      {/if}
      <form class="add" onsubmit={(e) => { e.preventDefault(); addChannel(); }}>
        <input placeholder="Name, e.g. phone" bind:value={form.name} required />
        <select bind:value={form.kind}>
          <option value="ntfy">ntfy</option>
          <option value="webhook">Webhook</option>
        </select>
        <input class="wide" placeholder={form.kind === 'ntfy' ? 'https://ntfy.sh/your-topic' : 'https://...'} bind:value={form.url} required />
        {#if form.kind === 'ntfy'}
          <input placeholder="Token (optional)" bind:value={form.token} />
        {:else}
          <select bind:value={form.format}>
            <option value="generic">Generic JSON</option>
            <option value="discord">Discord</option>
            <option value="slack">Slack</option>
          </select>
        {/if}
        <select bind:value={form.min_severity} title="Quietest alert this channel gets">
          <option value="info">Everything</option>
          <option value="warn">Warnings and up</option>
          <option value="critical">Critical only</option>
        </select>
        <label class="check"><input type="checkbox" bind:checked={form.full} /> Include amounts</label>
        <button class="btn primary" type="submit" disabled={busy}>Add channel</button>
      </form>
    </div>

    {#if config}
      <div class="card">
        <div class="card-head"><h2>Thresholds</h2></div>
        <div class="fields">
          {#each FIELDS as f}
            <label class="field">
              <span class="f-label">{f.label}</span>
              <input type="number" step={f.key === 'unusual_z' ? 0.1 : 1} bind:value={config[f.key]} />
              <span class="f-hint">{f.hint}</span>
            </label>
          {/each}
        </div>
        <p class="hint">Per-account low-balance lines and skipped budget categories are set with <code>fin alerts config</code>.</p>
        <button class="btn primary" disabled={busy} onclick={() => act(() => setAlertConfig(config!), 'Thresholds saved')}>Save</button>
      </div>
    {/if}
  </div>
</div>

<style>
  .page { display: flex; flex-direction: column; height: 100%; overflow: hidden; }
  .topbar { display: flex; align-items: center; gap: 16px; padding: 20px 28px; background: var(--surface); border-bottom: 1px solid var(--border); flex-shrink: 0; }
  .page-title { font-size: 20px; font-weight: 700; }
  .page-sub { font-size: 12px; color: var(--text-3); margin-top: 1px; }
  .content { flex: 1; overflow-y: auto; padding: 24px 28px; display: flex; flex-direction: column; gap: 18px; }
  .card { background: var(--surface); border-radius: var(--r); padding: 20px 24px; box-shadow: var(--shadow); }
  .card-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: 10px; }
  h2 { font-size: 14px; font-weight: 700; }
  .n { color: var(--text-3); font-weight: 500; margin-left: 4px; }

  .toggle { display: flex; border: 1px solid var(--border); border-radius: var(--r-sm); overflow: hidden; margin-left: auto; }
  .toggle button { padding: 7px 14px; background: var(--surface); border: none; font-size: 13px; color: var(--text-2); cursor: pointer; }
  .toggle button + button { border-left: 1px solid var(--border); }
  .toggle button.active { background: var(--surface-2); color: var(--text-1); font-weight: 600; }

  .btn { padding: 6px 12px; border: 1px solid var(--border); border-radius: var(--r-sm); background: var(--surface); color: var(--text-2); font-size: 12px; font-weight: 600; cursor: pointer; white-space: nowrap; }
  .btn:hover:not(:disabled) { border-color: var(--accent); color: var(--accent); }
  .btn:disabled { opacity: 0.5; cursor: default; }
  .btn.primary { background: var(--accent); border-color: var(--accent); color: var(--surface); }
  .btn.primary:hover:not(:disabled) { background: var(--accent-h); color: var(--surface); }
  .btn.ghost { background: transparent; }
  .btn.danger:hover:not(:disabled) { border-color: var(--neg); color: var(--neg); }

  .alerts, .channels { list-style: none; margin: 0; padding: 0; }
  /* Severity is the left rule, critical red, warn accent, info muted */
  .alert, .channel { display: flex; align-items: center; gap: 16px; padding: 12px 0 12px 12px; border-bottom: 1px solid var(--border-2); border-left: 3px solid var(--border); }
  .alert:last-child, .channel:last-child { border-bottom: none; }
  .sev-critical { border-left-color: var(--neg); }
  .sev-warn { border-left-color: var(--accent); }
  .sev-info { border-left-color: var(--text-3); }
  .alert.done, .channel.off { opacity: 0.55; }
  .a-main { flex: 1; min-width: 0; }
  .a-title { font-size: 14px; font-weight: 600; }
  .a-body { font-size: 12px; color: var(--text-2); margin-top: 3px; line-height: 1.45; }
  .a-meta { font-size: 11px; color: var(--text-3); margin-top: 4px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .a-actions { display: flex; gap: 8px; flex-shrink: 0; }
  .tag { font-size: 10px; font-weight: 500; color: var(--text-3); border: 1px solid var(--border); border-radius: 4px; padding: 1px 5px; margin-left: 4px; }

  .hint { font-size: 12px; color: var(--text-3); margin-bottom: 12px; line-height: 1.5; }
  .empty { text-align: center; color: var(--text-3); padding: 24px 0; font-size: 13px; }
  .status { font-size: 12px; color: var(--text-2); }
  .err { font-size: 12px; color: var(--neg); background: var(--neg-bg); border-radius: var(--r-sm); padding: 8px 12px; }

  .add { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; margin-top: 12px; padding-top: 14px; border-top: 1px solid var(--border-2); }
  .add input, .add select, .field input { padding: 6px 10px; border: 1px solid var(--border); border-radius: var(--r-sm); background: var(--surface-2); color: var(--text-1); font-size: 12px; outline: none; }
  .add input:focus, .field input:focus { border-color: var(--accent); }
  .add .wide { flex: 1; min-width: 220px; }
  .check { display: flex; align-items: center; gap: 5px; font-size: 12px; color: var(--text-2); }

  .fields { display: grid; grid-template-columns: repeat(auto-fill, minmax(190px, 1fr)); gap: 14px; margin-bottom: 12px; }
  .field { display: flex; flex-direction: column; gap: 4px; }
  .f-label { font-size: 12px; font-weight: 600; color: var(--text-2); }
  .f-hint { font-size: 11px; color: var(--text-3); }
  code { font-size: 11px; background: var(--surface-2); padding: 1px 4px; border-radius: 3px; }
</style>
