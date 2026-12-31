<!--
  @file   Connections.svelte
  @brief  Plaid and Wise tokens, bank linking and syncing
  @date   2026-12-19
  @author Aryan Kashem
-->
<script lang="ts">
  import { plaidCreateLinkToken, plaidExchangeToken, plaidSync, wiseSync, setSecret } from '$lib/api.js';

  let { secrets, reload }: { secrets: Record<string, boolean>; reload: () => Promise<void> } = $props();

  let wiseToken = $state('');
  let plaidId = $state('');
  let plaidSecret = $state('');
  let busy = $state('');
  let message = $state('');
  let error = $state('');

  const plaidReady = $derived(secrets.PLAID_CLIENT_ID && secrets.PLAID_SECRET);

  async function run(label: string, f: () => Promise<string>) {
    busy = label; error = ''; message = '';
    try { message = await f(); await reload(); } catch (e) { error = String(e); } finally { busy = ''; }
  }

  const saveWise = () => run('Saving', async () => {
    await setSecret('WISE_API_TOKEN', wiseToken);
    wiseToken = '';
    return 'Wise token saved.';
  });

  const savePlaid = () => run('Saving', async () => {
    await setSecret('PLAID_CLIENT_ID', plaidId);
    await setSecret('PLAID_SECRET', plaidSecret);
    plaidId = plaidSecret = '';
    return 'Plaid keys saved.';
  });

  type PlaidMeta = { institution?: { name?: string } };
  type PlaidApi = { create(o: object): { open(): void } };

  /** Plaid only allows its script from its own CDN, so it is loaded when needed */
  function loadPlaid(): Promise<PlaidApi> {
    const w = window as unknown as { Plaid?: PlaidApi };
    if (w.Plaid) return Promise.resolve(w.Plaid);
    return new Promise((resolve, reject) => {
      const s = document.createElement('script');
      s.src = 'https://cdn.plaid.com/link/v2/stable/link-initialize.js';
      s.onload = () => (w.Plaid ? resolve(w.Plaid) : reject('Plaid did not load'));
      s.onerror = () => reject('Could not load Plaid, check your internet connection');
      document.head.appendChild(s);
    });
  }

  const linkBank = () => run('Waiting for Plaid', async () => {
    const token = await plaidCreateLinkToken();
    const plaid = await loadPlaid();
    const linked = await new Promise<[string, string] | null>((resolve, reject) => {
      plaid.create({
        token,
        onSuccess: (pub: string, meta: PlaidMeta) => resolve([pub, meta.institution?.name ?? 'Bank']),
        onExit: (e: { error_message?: string } | null) =>
          e ? reject(e.error_message ?? 'Plaid closed with an error') : resolve(null),
      }).open();
    });
    if (!linked) return 'Linking cancelled.';
    await plaidExchangeToken(linked[0], linked[1]);
    return `Linked ${linked[1]}. Sync to bring its transactions in.`;
  });
</script>

<section class="card">
  <h2>Bank connections</h2>
  <p class="hint">Tokens are kept in Windows Credential Manager, not in the database or its backups. Banks Plaid does not cover can use a CSV file below.</p>

  <div class="row">
    <strong class="who">Wise</strong>
    <label>API token {secrets.WISE_API_TOKEN ? '(set)' : '(not set)'}
      <input type="password" autocomplete="off" bind:value={wiseToken} placeholder={secrets.WISE_API_TOKEN ? 'Replace token' : 'Paste token'} /></label>
    <button class="btn" disabled={!wiseToken.trim() || !!busy} onclick={saveWise}>Save Wise token</button>
    <button class="btn primary" disabled={!secrets.WISE_API_TOKEN || !!busy} onclick={() => run('Syncing Wise', () => wiseSync())}>Sync Wise</button>
  </div>

  <div class="row divide">
    <strong class="who">Plaid</strong>
    <label>Client id {secrets.PLAID_CLIENT_ID ? '(set)' : '(not set)'} <input autocomplete="off" bind:value={plaidId} /></label>
    <label>Secret {secrets.PLAID_SECRET ? '(set)' : '(not set)'} <input type="password" autocomplete="off" bind:value={plaidSecret} /></label>
    <button class="btn" disabled={!plaidId.trim() || !plaidSecret.trim() || !!busy} onclick={savePlaid}>Save Plaid keys</button>
    <button class="btn primary" disabled={!plaidReady || !!busy} onclick={linkBank}>Link a bank</button>
    <button class="btn" disabled={!plaidReady || !!busy} onclick={() => run('Syncing Plaid', () => plaidSync())}>Sync linked banks</button>
  </div>

  {#if busy}<p class="hint" role="status">{busy}…</p>{/if}
  {#if message}<p class="ok" role="status">{message}</p>{/if}
  {#if error}<p class="err">{error}</p>{/if}
</section>

<style>
  .who { width: 48px; font-size: 13px; padding-bottom: 6px; }
</style>
