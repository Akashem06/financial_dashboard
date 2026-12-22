/************************************************************************************************
 * @file   money.svelte.ts
 *
 * @brief  Money formatting and the reporting currency every page shares
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
import { getFxRates } from './api.js';

/** Reporting currency and display rates, 1 unit of a code = rates[code] reporting units */
export const report = $state<{ currency: string; rates: Record<string, number> }>({
  currency: 'CAD',
  rates: {},
});

/** Load the reporting currency and today's rates from the ledger */
export async function loadReport(): Promise<void> {
  const fx = await getFxRates();
  report.currency = fx.reporting;
  report.rates = fx.rates;
}

/** Digits after the decimal point, 2 for CAD, 0 for JPY */
export function digits(currency: string): number {
  try {
    return new Intl.NumberFormat('en-CA', { style: 'currency', currency }).resolvedOptions()
      .maximumFractionDigits ?? 2;
  } catch {
    return 2;
  }
}

/** Absolute amount as plain text, whole units unless cents is set */
export function amount(minor: number, currency = report.currency, cents = false): string {
  const d = digits(currency);
  return (Math.abs(minor) / 10 ** d).toLocaleString('en-CA', {
    minimumFractionDigits: cents ? d : 0,
    maximumFractionDigits: cents ? d : 0,
  });
}

/** "CAD 1,234", with a minus sign when negative */
export function money(minor: number, currency = report.currency, cents = false): string {
  return `${minor < 0 ? '\u2212' : ''}${currency} ${amount(minor, currency, cents)}`;
}

/** Minor units as an editable decimal, "-12.34" */
export function decimal(minor: number, currency: string): string {
  const d = digits(currency);
  return (minor / 10 ** d).toFixed(d);
}

/** Estimate an amount in the reporting currency at today's rate, null when no rate is known */
export function toReport(minor: number, currency: string): number | null {
  if (currency === report.currency) return minor;
  const rate = report.rates[currency];
  if (!rate) return null;
  return (minor * rate * 10 ** digits(report.currency)) / 10 ** digits(currency);
}
