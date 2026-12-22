<!--
  @file   Accounts.svelte
  @brief  Add accounts, record known balances, set opening date and interest
  @date   2026-12-19
  @author Aryan Kashem
-->
<script lang="ts">
  import { addAccount, setAccountBalance, setAccountDetails } from '$lib/api.js';
  import { money, decimal } from '$lib/money.svelte.js';
  import type { Account } from '$lib/types.js';

  let { accounts, currencies, reload }: {
    accounts: Account[]; currencies: string[]; reload: () => Promise<void>;
  } = $props();

  const KINDS = ['chequing', 'savings', 'credit_card', 'investment', 'loan', 'cash'];
  const today = new Date().toLocaleDateString('en-CA');

  let draft = $state({ name: '', institution: '', kind: 'chequing', currency: 'CAD' });
  let editing = $state<number | null>(null);
  let edit = $state({ date: today, amount: '', opened: '', rate: '', archived: false });
  let error = $state('');

  async function run(f: () => Promise<unknown>): Promise<boolean> {
    error = '';
    try { await f(); await reload(); return true; } catch (e) { error = String(e); return false; }
  }

  async function add() {
    if (await run(() => addAccount({ ...draft }))) draft.name = '';
  }

  function open(a: Account) {
    editing = editing === a.id ? null : a.id;
    edit = {
      date: today, amount: '', opened: a.opened_on ?? '',
      rate: a.interest_rate_bps ? (a.interest_rate_bps / 100).toFixed(2) : '', archived: a.archived,
    };
  }

  async function save(a: Account) {
    const rate = edit.rate.trim() === '' ? 0 : Number(edit.rate);
    if (!Number.isFinite(rate)) { error = 'Interest must be a number like 6.95'; return; }
    const ok = await run(async () => {
      if (edit.amount.trim()) await setAccountBalance(a.id, edit.date, edit.amount);
      await setAccountDetails(a.id, edit.opened || null, Math.round(rate * 100) || null, edit.archived);
    });
    if (ok) editing = null;
  }
</script>

<section class="card">
  <h2>Accounts</h2>
  <p class="hint">One known balance per account makes its whole history right. The app works forward and back from it.</p>

  {#if accounts.length}
    <div class="scroll"><table>
      <thead><tr><th>Account</th><th>Kind</th><th class="num">Transactions</th><th>Last import</th><th class="num">Known balance</th><th></th></tr></thead>
      <tbody>
        {#each accounts as a (a.id)}
          <tr>
            <td>{a.name}{#if a.archived} <span class="muted">archived</span>{/if}</td>
            <td>{a.kind.replace('_', ' ')}, {a.currency}</td>
            <td class="num">{a.tx_count}</td>
            <td>{a.last_import ?? 'never'}</td>
            <td class="num">{a.balance_minor === null ? 'not set' : money(a.balance_minor, a.currency, true)}</td>
            <td class="num"><button class="btn" onclick={() => open(a)}>{editing === a.id ? 'Close' : 'Edit'}</button></td>
          </tr>
          {#if editing === a.id}
            <tr><td colspan="6">
              <div class="row">
                <label>Balance ({a.currency}, negative if you owe it)
                  <input bind:value={edit.amount} placeholder={a.balance_minor === null ? '0.00' : decimal(a.balance_minor, a.currency)} /></label>
                <label>On date <input type="date" bind:value={edit.date} /></label>
                <label>Opened on <input type="date" bind:value={edit.opened} /></label>
                {#if a.kind === 'loan'}<label>Interest % a year <input bind:value={edit.rate} placeholder="0" /></label>{/if}
                <label class="inline"><input type="checkbox" bind:checked={edit.archived} /> Archived</label>
                <button class="btn primary" onclick={() => save(a)}>Save account</button>
              </div>
            </td></tr>
          {/if}
        {/each}
      </tbody>
    </table></div>
  {:else}
    <p class="empty">No accounts yet. Add the first one below.</p>
  {/if}

  <div class="row divide">
    <label>Name <input bind:value={draft.name} placeholder="Everyday chequing" /></label>
    <label>Bank <input bind:value={draft.institution} placeholder="Bank name" /></label>
    <label>Kind <select bind:value={draft.kind}>{#each KINDS as k}<option value={k}>{k.replace('_', ' ')}</option>{/each}</select></label>
    <label>Currency <select bind:value={draft.currency}>{#each currencies as c}<option>{c}</option>{/each}</select></label>
    <button class="btn primary" disabled={!draft.name.trim()} onclick={add}>Add account</button>
  </div>
  {#if error}<p class="err">{error}</p>{/if}
</section>
