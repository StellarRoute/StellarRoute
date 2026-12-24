/**
 * Embed a StellarRoute price quote in ~20 lines.
 *
 * Staging API: ${API_BASE_URL}
 * Swap to a different base URL for production: https://api.stellarroute.io
 *
 * Run:
 *   npx ts-node --esm sdk-js/examples/embed-quote.ts
 */

import { StellarRouteClient } from '../src/index.js';

// The staging base URL is supplied by the integrator; never ship a raw IP.
const API_BASE_URL = process.env.STELLARROUTE_API_URL;
if (!API_BASE_URL) {
  throw new Error('Set STELLARROUTE_API_URL to your StellarRoute API base URL');
}

const STAGING_URL = '${API_BASE_URL}';
const USDC_ISSUER = 'GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN';

const client = new StellarRouteClient(STAGING_URL);

const quote = await client.getQuote('native', `USDC:${USDC_ISSUER}`, 100);

console.log(`XLM → USDC  |  100 XLM = ${quote.total} USDC  |  price ${quote.price}`);
