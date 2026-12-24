import { fileURLToPath } from "node:url";
import type { NextConfig } from "next";
import bundleAnalyzer from "@next/bundle-analyzer";
import { enforceFrontendProductionEnv } from "./lib/env-guard";

// Fail `next build` early when production/Vercel production env is misconfigured (#1036).
enforceFrontendProductionEnv(process.env);

const withBundleAnalyzer = bundleAnalyzer({
  enabled: process.env.ANALYZE === "true",
});

const freighterE2EMock = fileURLToPath(
  new URL("./__mocks__/@stellar/freighter-api.browser.ts", import.meta.url)
);

const e2eAliasConfig: Partial<NextConfig> =
  process.env.PLAYWRIGHT_E2E === "true"
    ? {
        // Next 16 defaults to Turbopack; webpack alias is used with `next dev --webpack`.
        turbopack: {},
        webpack: (config, { isServer }) => {
          if (!isServer) {
            config.resolve.alias = {
              ...(config.resolve.alias ?? {}),
              "@stellar/freighter-api": freighterE2EMock,
            };
          }
          return config;
        },
      }
    : {};

// Content Security Policy, shipped report-only so it can be validated against
// real traffic before enforcement. Origins match the wallets, bridge, and API
// hosts the app talks to (see lib/network-endpoints.ts and lib/wallet).
const CSP_REPORT_ONLY = [
  "default-src 'self'",
  "base-uri 'self'",
  "object-src 'none'",
  "frame-ancestors 'none'",
  "form-action 'self'",
  "script-src 'self' 'unsafe-inline' 'unsafe-eval' https://vercel.live",
  "style-src 'self' 'unsafe-inline'",
  "img-src 'self' data: blob: https://vercel.live",
  "font-src 'self' data:",
  [
    "connect-src 'self'",
    'https://horizon-testnet.stellar.org',
    'https://horizon.stellar.org',
    'https://soroban-testnet.stellar.org',
    'https://soroban-mainnet.stellar.org',
    'https://*.walletconnect.com',
    'wss://*.walletconnect.com',
    'https://*.walletconnect.org',
    'wss://*.walletconnect.org',
    'https://verify.walletconnect.com',
    'https://explorer-api.walletconnect.com',
    'https://*.reown.com',
    'https://ethereum.publicnode.com',
    'https://ethereum-sepolia.publicnode.com',
    'https://mainnet.base.org',
    'https://sepolia.base.org',
    'https://arb1.arbitrum.io',
    'https://sepolia-rollup.arbitrum.io',
    'https://iris-api.circle.com',
    'https://iris-api-sandbox.circle.com',
    'https://api.stellarroute.xyz',
    'https://*.stellarroute.app',
    'https://stellarroute.app',
    'https://34.224.110.144.sslip.io',
    'http://localhost:8080',
    'ws://localhost:8080',
    'https://vercel.live',
  ].join(' '),
  "worker-src 'self' blob:",
  "frame-src 'self' https://vercel.live",
  "manifest-src 'self'",
].join('; ');

/** Baseline security headers plus the report-only CSP above. */
const SECURITY_HEADERS = [
  { key: 'X-Content-Type-Options', value: 'nosniff' },
  { key: 'Referrer-Policy', value: 'strict-origin-when-cross-origin' },
  { key: 'X-Frame-Options', value: 'DENY' },
  { key: 'Content-Security-Policy-Report-Only', value: CSP_REPORT_ONLY },
];

const nextConfig: NextConfig = {
  reactStrictMode: true,
  poweredByHeader: false,
  images: {
    remotePatterns: [],
  },
  async headers() {
    return [
      {
        source: '/:path*',
        headers: SECURITY_HEADERS,
      },
    ];
  },
  async rewrites() {
    const backendUrl = process.env.BACKEND_URL;
    if (!backendUrl) return [];
    return [
      {
        source: "/api/v1/:path*",
        destination: `${backendUrl}/api/v1/:path*`,
      },
    ];
  },
  ...e2eAliasConfig,
};

export default withBundleAnalyzer(nextConfig);
