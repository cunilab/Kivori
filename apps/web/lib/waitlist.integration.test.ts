import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { getPlatformProxy, type PlatformProxy } from 'wrangler';
import { NextRequest } from 'next/server';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { POST } from '@/app/api/waitlist/route';
import PrivacyPage from '@/app/privacy/page';
import { WaitlistSection } from '@/components/waitlist-section';
import { TURNSTILE_TEST_SECRET_KEY, TURNSTILE_TEST_SITE_KEY, type WaitlistDb } from './waitlist';

interface LocalStatement {
  bind(...values: unknown[]): LocalStatement;
  run(): Promise<{ meta: { changes: number } }>;
  all(): Promise<{ results: Record<string, unknown>[] }>;
  first(): Promise<Record<string, unknown> | null>;
}

interface LocalDb extends WaitlistDb {
  prepare(sql: string): LocalStatement;
}

// Use the adapter's runtime injection rather than mocking its re-exported package entry.
const contextKey = Symbol.for('__cloudflare-context__');
const context = { env: {} as Record<string, unknown> };

describe('local waitlist rehearsal (local D1, mocked Turnstile and Worker context)', () => {
  const directory = mkdtempSync(join(tmpdir(), 'solmarin-waitlist-test-'));
  let platform: PlatformProxy<{ WAITLIST_DB: LocalDb }> | undefined;
  let db: LocalDb;
  const verify = vi.fn<typeof fetch>(async () => Response.json({ success: true }));
  const limit = vi.fn(async () => ({ success: true }));
  const record = vi.fn();

  beforeAll(async () => {
    const configPath = join(directory, 'wrangler.json');
    writeFileSync(
      configPath,
      JSON.stringify({
        name: 'solmarin-waitlist-local-test',
        compatibility_date: '2026-09-01',
        d1_databases: [
          { binding: 'WAITLIST_DB', database_name: 'local-test', database_id: 'local-test' },
        ],
      }),
    );
    platform = await getPlatformProxy<{ WAITLIST_DB: LocalDb }>({
      configPath,
      persist: false,
      remoteBindings: false,
      envFiles: [],
    });
    db = platform.env.WAITLIST_DB;
    await db
      .prepare(readFileSync(new URL('../migrations/0001_waitlist.sql', import.meta.url), 'utf8'))
      .run();
  });

  afterAll(async () => {
    try {
      await platform?.dispose();
    } finally {
      rmSync(directory, { recursive: true, force: true });
    }
  });

  beforeEach(async () => {
    vi.clearAllMocks();
    await db.prepare('DELETE FROM waitlist').run();
    context.env = {
      WAITLIST_DB: db,
      WAITLIST_RATE_LIMITER: { limit },
      SIGNUPS: { writeDataPoint: record },
      TURNSTILE_SITE_KEY: TURNSTILE_TEST_SITE_KEY,
      CONTACT_EMAIL: 'privacy@example.com',
    };
    vi.stubGlobal(contextKey, context);
    vi.stubEnv('CONTACT_EMAIL', '');
    vi.stubGlobal('fetch', verify);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.unstubAllEnvs();
  });

  function signup(overrides: Record<string, unknown> = {}): Promise<Response> {
    return POST(
      new NextRequest('http://localhost/api/waitlist', {
        method: 'POST',
        headers: { 'content-type': 'application/json', 'cf-connecting-ip': '192.0.2.1' },
        body: JSON.stringify({
          email: ' Rehearsal@Example.COM ',
          product: 'solmarin',
          turnstileToken: 'local-mock-token',
          utm_campaign: 'x'.repeat(101),
          ...overrides,
        }),
      }),
    );
  }

  it('stores and deduplicates signups, then deletes only the requested address across products', async () => {
    const first = await signup();
    const duplicate = await signup({ email: 'rehearsal@example.com' });
    expect(first.status).toBe(200);
    expect(duplicate.status).toBe(200);
    expect(await duplicate.json()).toEqual(await first.json());
    expect(
      (await db.prepare('SELECT email, product, utm_campaign FROM waitlist').all()).results,
    ).toEqual([{ email: 'rehearsal@example.com', product: 'solmarin', utm_campaign: null }]);
    expect((await signup({ product: 'general' })).status).toBe(200);
    expect((await signup({ email: 'keep@example.com' })).status).toBe(200);

    const address = 'rehearsal@example.com';
    const count = db.prepare('SELECT COUNT(*) AS count FROM waitlist WHERE email = ?1');
    expect(await count.bind(address).first()).toEqual({ count: 2 });
    expect(
      (await db.prepare('DELETE FROM waitlist WHERE email = ?1').bind(address).run()).meta.changes,
    ).toBe(2);
    expect(await count.bind(address).first()).toEqual({ count: 0 });
    expect((await db.prepare('SELECT email FROM waitlist').all()).results).toEqual([
      { email: 'keep@example.com' },
    ]);

    const form = verify.mock.calls[0]?.[1]?.body as FormData;
    expect(form.get('secret')).toBe(TURNSTILE_TEST_SECRET_KEY);
    expect(form.get('response')).toBe('local-mock-token');
    expect(limit).toHaveBeenCalledWith({ key: '192.0.2.1' });
    expect(record).toHaveBeenCalledTimes(4);
    for (const [point] of record.mock.calls) {
      expect(point).toMatchObject({ doubles: [1], indexes: [expect.any(String)] });
      expect(JSON.stringify(point)).not.toMatch(/@|192\.0\.2\.1|local-mock-token/);
    }
    const columns = (await db.prepare('PRAGMA table_info(waitlist)').all()).results.map(
      (column) => column.name,
    );
    expect(columns).not.toContain('ip');
    expect(columns).not.toContain('turnstileToken');
  });

  it('accepts the canonical SLM-CP choice alongside the historic product alias', async () => {
    expect((await signup({ product: 'slm-cp' })).status).toBe(200);
    expect((await db.prepare('SELECT product FROM waitlist').all()).results).toEqual([
      { product: 'slm-cp' },
    ]);
  });

  it.each([
    'missing database',
    'missing real secret',
    'failed human check',
    'rate limited',
    'honeypot',
  ])('%s does not store a row', async (scenario) => {
    if (scenario === 'missing database') delete context.env.WAITLIST_DB;
    if (scenario === 'missing real secret')
      context.env.TURNSTILE_SITE_KEY = 'real-widget-placeholder';
    if (scenario === 'failed human check')
      verify.mockResolvedValueOnce(Response.json({ success: false }));
    if (scenario === 'rate limited') limit.mockResolvedValueOnce({ success: false });
    const response = await signup(
      scenario === 'honeypot' ? { website: 'https://example.com' } : {},
    );
    const expected = {
      'missing database': 503,
      'missing real secret': 403,
      'failed human check': 403,
      'rate limited': 429,
      honeypot: 200,
    };
    expect(response.status).toBe(expected[scenario as keyof typeof expected]);
    expect(await db.prepare('SELECT COUNT(*) AS count FROM waitlist').first()).toEqual({
      count: 0,
    });
    expect(record).not.toHaveBeenCalled();
    if (['missing database', 'missing real secret', 'honeypot'].includes(scenario)) {
      expect(verify).not.toHaveBeenCalled();
    }
  });

  it('reads Secrets Store bindings for signup and sends only the site key to the form', async () => {
    const site = vi.fn(async () => 'stored-public-site-key');
    const secret = vi.fn(async () => 'stored-private-secret-key');
    context.env.TURNSTILE_SITE_KEY = { get: site };
    context.env.TURNSTILE_SECRET_KEY = { get: secret };
    const section = await WaitlistSection({});
    expect(section.props).toMatchObject({ siteKey: 'stored-public-site-key' });
    expect(JSON.stringify(section.props)).not.toContain('stored-private-secret-key');
    expect(secret).not.toHaveBeenCalled();
    const response = await signup();
    expect(response.status).toBe(200);
    const form = verify.mock.calls[0]![1]!.body as FormData;
    expect(form.get('secret')).toBe('stored-private-secret-key');
    expect(secret).toHaveBeenCalledOnce();
    expect(await db.prepare('SELECT COUNT(*) AS count FROM waitlist').first()).toEqual({
      count: 1,
    });
  });

  it.each([
    ['site', 'throws'],
    ['site', 'empty'],
    ['site', 'missing'],
    ['secret', 'throws'],
    ['secret', 'empty'],
  ])('fails closed when the %s binding is %s', async (key, failure) => {
    context.env.TURNSTILE_SITE_KEY = { get: async () => 'stored-public-site-key' };
    context.env.TURNSTILE_SECRET_KEY = { get: async () => 'stored-private-secret-key' };
    const name = key === 'site' ? 'TURNSTILE_SITE_KEY' : 'TURNSTILE_SECRET_KEY';
    if (failure === 'missing') delete context.env[name];
    else
      context.env[name] = {
        get: async () => {
          if (failure === 'throws') throw new Error('sensitive-provider-error');
          return '   ';
        },
      };
    const response = await signup();
    expect(response.status).toBe(503);
    expect(await response.text()).not.toMatch(/sensitive-provider-error|stored-private/);
    expect(verify).not.toHaveBeenCalled();
    expect(record).not.toHaveBeenCalled();
    expect(await db.prepare('SELECT COUNT(*) AS count FROM waitlist').first()).toEqual({
      count: 0,
    });
    if (key === 'site') {
      const markup = renderToStaticMarkup(await WaitlistSection({}));
      expect(markup).toContain('Signup is temporarily unavailable.');
      expect(markup).not.toMatch(/sensitive-provider-error|1x000/);
    }
  });

  it('keeps test keys confined to plain Next dev rendering', async () => {
    Reflect.deleteProperty(globalThis, contextKey);
    expect((await WaitlistSection({})).props).toMatchObject({ siteKey: TURNSTILE_TEST_SITE_KEY });
  });

  it('renders the Worker contact, local fallback and unconfigured privacy message', () => {
    expect(renderToStaticMarkup(PrivacyPage())).toContain('href="mailto:privacy@example.com"');
    Reflect.deleteProperty(globalThis, contextKey);
    vi.stubEnv('CONTACT_EMAIL', ' local-privacy@example.com ');
    expect(renderToStaticMarkup(PrivacyPage())).toContain(
      'href="mailto:local-privacy@example.com"',
    );
    vi.stubEnv('CONTACT_EMAIL', '');
    const unconfigured = renderToStaticMarkup(PrivacyPage());
    expect(unconfigured).toContain('Contact details will be published here before launch.');
    expect(unconfigured).not.toContain('mailto:');
  });
});
