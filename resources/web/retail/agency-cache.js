/* The caller's agency tree, cached for the page load. Bookings, booking,
   finance and reports all read it through subtree(); the agencies screen
   calls forgetAgencies() after a create or an edit so the next read refetches. */

import { api } from './core.js';

let agencyCache = null;

/** The caller's agency tree (sub-agencies), loaded once per page load and
    only for a role that manages sub-agencies. */
export async function subtree(ctx) {
  if (!ctx.can('manage_subagencies')) return [];
  if (!agencyCache) agencyCache = (await api.agencies()).agencies || [];
  return agencyCache;
}

/** Forget the cached tree (after an agency was created or changed). */
export function forgetAgencies() { agencyCache = null; }
