'use client';

import Link from 'next/link';
import { useTheme } from 'next-themes';
import { useEffect, useId, useRef, useState, type FormEvent, type ReactElement } from 'react';
import { CheckCircle2Icon } from 'lucide-react';
import { Button } from '@solmarin/ui/components/button';
import { Card } from '@solmarin/ui/components/card';
import { Input } from '@solmarin/ui/components/input';
import { Label } from '@solmarin/ui/components/label';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@solmarin/ui/components/select';
import { Textarea } from '@solmarin/ui/components/textarea';
import { JOINED_EVENT } from '@/lib/demo';
import { HONEYPOT_FIELD, LIMITS, normalizeAttribution } from '@/lib/waitlist';

export interface ProductOption {
  slug: string;
  name: string;
}

interface WaitlistFormProps {
  /** Turnstile site key, read from the Worker env at request time by the server component. */
  siteKey: string;
  products: ProductOption[];
  /** Pre-selected product slug (`?product=`, or the product page); unknown values fall back. */
  initialProduct?: string | undefined;
  /** Prefix for element ids, so two forms on one page never clash. */
  idPrefix?: string | undefined;
  /**
   * `card` is the full form (email, edition, use case) for sheets and the waitlist page.
   * `inline` is the one-field pill used in the hero and the closing band.
   */
  variant?: 'card' | 'inline' | undefined;
}

interface TurnstileApi {
  render(
    container: HTMLElement,
    options: {
      sitekey: string;
      callback: (token: string) => void;
      'expired-callback': () => void;
      'error-callback': () => void;
      appearance?: 'always' | 'execute' | 'interaction-only';
      theme?: 'auto' | 'light' | 'dark';
    },
  ): string;
  reset(widgetId?: string): void;
  remove(widgetId?: string): void;
}

declare global {
  interface Window {
    turnstile?: TurnstileApi;
  }
}

const SCRIPT_SRC = 'https://challenges.cloudflare.com/turnstile/v0/api.js?render=explicit';

type Status = 'idle' | 'submitting' | 'success' | 'error';

function loadTurnstile(): Promise<TurnstileApi> {
  return new Promise((resolve, reject) => {
    if (window.turnstile) return resolve(window.turnstile);
    const done = (): void =>
      window.turnstile ? resolve(window.turnstile) : reject(new Error('turnstile'));
    const existing = document.querySelector<HTMLScriptElement>(`script[src="${SCRIPT_SRC}"]`);
    const script = existing ?? document.createElement('script');
    script.addEventListener('load', done);
    script.addEventListener('error', () => reject(new Error('turnstile')));
    if (!existing) {
      script.src = SCRIPT_SRC;
      script.async = true;
      document.head.appendChild(script);
    }
  });
}

export function WaitlistForm({
  siteKey,
  products,
  initialProduct,
  idPrefix = 'waitlist',
  variant = 'card',
}: WaitlistFormProps): ReactElement {
  const { resolvedTheme } = useTheme();
  const uid = useId();
  const id = (name: string): string => `${idPrefix}${uid}-${name}`;
  const formRef = useRef<HTMLFormElement>(null);
  const widgetRef = useRef<HTMLDivElement>(null);
  const widgetId = useRef<string | undefined>(undefined);
  const [status, setStatus] = useState<Status>('idle');
  const completed = status === 'success';
  const [message, setMessage] = useState('');
  const [token, setToken] = useState('');
  const [attribution, setAttribution] = useState({
    utm_source: '',
    utm_medium: '',
    utm_campaign: '',
    referrer: '',
  });

  const productItems = [
    { value: 'general', label: 'Any / not sure yet' },
    ...products.map((product) => ({ value: product.slug, label: product.name })),
  ];
  const selected =
    initialProduct && products.some((product) => product.slug === initialProduct)
      ? initialProduct
      : 'general';

  // UTM parameters and the referrer are read in the browser (the page itself is not cached per URL).
  useEffect(() => {
    const params = new URLSearchParams(window.location.search);
    setAttribution({
      utm_source: normalizeAttribution(params.get('utm_source'), LIMITS.utm),
      utm_medium: normalizeAttribution(params.get('utm_medium'), LIMITS.utm),
      utm_campaign: normalizeAttribution(params.get('utm_campaign'), LIMITS.utm),
      referrer: normalizeAttribution(document.referrer, LIMITS.referrer),
    });
  }, []);

  // Load Turnstile lazily: when the form nears the viewport (or at once without IntersectionObserver).
  useEffect(() => {
    if (!resolvedTheme || completed) return;
    const form = formRef.current;
    let cancelled = false;
    const start = (): void => {
      loadTurnstile()
        .then((api) => {
          if (cancelled || !widgetRef.current || widgetId.current !== undefined) return;
          widgetId.current = api.render(widgetRef.current, {
            sitekey: siteKey,
            callback: (value) => {
              if (!cancelled) setToken(value);
            },
            'expired-callback': () => {
              if (!cancelled) setToken('');
            },
            'error-callback': () => {
              if (!cancelled) setToken('');
            },
            // Stay invisible unless Cloudflare actually needs the visitor to click something.
            appearance: 'interaction-only',
            theme: resolvedTheme === 'dark' ? 'dark' : 'light',
          });
        })
        .catch(() => {
          if (!cancelled) {
            setStatus('error');
            setMessage('The human check could not load. Check your connection and reload.');
          }
        });
    };
    const cleanup = (): void => {
      cancelled = true;
      if (widgetId.current !== undefined) window.turnstile?.remove(widgetId.current);
      widgetId.current = undefined;
      setToken('');
    };
    if (!form || typeof IntersectionObserver === 'undefined') {
      start();
      return cleanup;
    }
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          observer.disconnect();
          start();
        }
      },
      { rootMargin: '300px' },
    );
    observer.observe(form);
    return () => {
      observer.disconnect();
      cleanup();
    };
  }, [siteKey, resolvedTheme, completed]);

  async function onSubmit(event: FormEvent<HTMLFormElement>): Promise<void> {
    event.preventDefault();
    if (status === 'submitting') return;
    if (!token) {
      setStatus('error');
      setMessage('Please wait for the human check to finish, then send again.');
      return;
    }
    setStatus('submitting');
    setMessage('');
    const body: Record<string, string> = {};
    new FormData(event.currentTarget).forEach((value, key) => {
      if (typeof value === 'string') body[key] = value;
    });
    body.turnstileToken = token;
    try {
      const response = await fetch('/api/waitlist', {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify(body),
      });
      const data = (await response.json().catch(() => null)) as { message?: string } | null;
      if (response.ok) {
        setStatus('success');
        // Lets the demo asa on the page celebrate.
        window.dispatchEvent(new Event(JOINED_EVENT));
        return;
      }
      setStatus('error');
      setMessage(data?.message ?? 'Something went wrong. Try again.');
    } catch {
      setStatus('error');
      setMessage('We could not reach the server. Check your connection and try again.');
    }
    // A Turnstile token works once, so a failed attempt needs a fresh one.
    setToken('');
    if (widgetId.current !== undefined) window.turnstile?.reset(widgetId.current);
  }

  const submitting = status === 'submitting';
  const inline = variant === 'inline';

  if (status === 'success') {
    return inline ? (
      <div role="status" className="max-w-[440px]">
        <p className="flex items-center gap-2 font-display text-xl font-semibold tracking-tight text-teal">
          <CheckCircle2Icon className="size-5" aria-hidden="true" />
          You&apos;re on the list.
        </p>
        <p className="mt-1.5 text-muted-foreground">
          Asa is thrilled. We will email you about Solmarin, starting with the product you chose if
          you picked one. You can ask us to delete your details any time.
        </p>
      </div>
    ) : (
      <Card role="status" className="rounded-lg p-8 text-center shadow-sm">
        <CheckCircle2Icon className="mx-auto size-10 text-primary" aria-hidden="true" />
        <p className="mt-3 font-display text-2xl font-semibold tracking-tight">
          You&apos;re on the list
        </p>
        <p className="mt-2 text-muted-foreground">
          We will email you about Solmarin, starting with the product you chose if you picked one.
          You can ask us to delete your details any time.
        </p>
      </Card>
    );
  }

  const hidden = (
    <>
      {/* Honeypot: hidden from people and from assistive tech; bots fill it in. */}
      <div aria-hidden="true" className="absolute -left-[9999px] h-0 w-0 overflow-hidden">
        <label htmlFor={id('website')}>Leave this field empty</label>
        <Input
          id={id('website')}
          name={HONEYPOT_FIELD}
          type="text"
          tabIndex={-1}
          autoComplete="off"
        />
      </div>
      <input type="hidden" name="utm_source" value={attribution.utm_source} />
      <input type="hidden" name="utm_medium" value={attribution.utm_medium} />
      <input type="hidden" name="utm_campaign" value={attribution.utm_campaign} />
      <input type="hidden" name="referrer" value={attribution.referrer} />
    </>
  );

  const errorLine = (
    <p
      role={status === 'error' ? 'alert' : undefined}
      className={`mt-2 min-h-5 text-sm ${status === 'error' ? 'font-medium text-destructive' : ''}`}
    >
      {status === 'error' ? message : ''}
    </p>
  );

  if (inline) {
    return (
      <form ref={formRef} onSubmit={onSubmit} className="w-full max-w-[440px]">
        <div className="flex flex-col gap-2 rounded-md border border-border bg-card p-1.5 focus-within:border-teal sm:flex-row">
          <Label htmlFor={id('email')} className="sr-only">
            Email
          </Label>
          <Input
            id={id('email')}
            name="email"
            type="email"
            required
            autoComplete="email"
            placeholder="you@example.com"
            maxLength={LIMITS.email}
            className="h-11 min-w-0 flex-1 rounded-md border-0 bg-transparent px-3.5 text-base shadow-none ring-0 focus-visible:ring-0"
          />
          <input type="hidden" name="product" value={selected} />
          <Button
            type="submit"
            size="lg"
            disabled={submitting}
            aria-busy={submitting}
            className="site-button h-11 px-5 text-[0.95rem] disabled:cursor-wait"
          >
            {submitting ? 'Sending...' : 'Join the waitlist'}
          </Button>
        </div>
        {hidden}
        <div ref={widgetRef} className="mt-3 min-h-[65px]" />
        {errorLine}
        <p className="mt-1 text-xs text-muted-foreground">
          We will email you about Solmarin, starting with the product you choose if you pick one.
          You can ask us to delete your details any time. See the{' '}
          <Link href="/privacy" className="underline">
            privacy page
          </Link>
          .
        </p>
      </form>
    );
  }

  return (
    <Card className="w-full rounded-lg p-6 text-left shadow-sm sm:p-8">
      <form ref={formRef} onSubmit={onSubmit} className="w-full">
        <div>
          <Label htmlFor={id('email')}>Email</Label>
          <Input
            id={id('email')}
            name="email"
            type="email"
            required
            autoComplete="email"
            maxLength={LIMITS.email}
            className="mt-1.5 h-11 rounded-md px-3.5 text-base"
          />
        </div>
        <div className="mt-4">
          <Label htmlFor={id('product')}>Edition</Label>
          <Select name="product" defaultValue={selected} key={selected} items={productItems}>
            <SelectTrigger
              id={id('product')}
              className="mt-1.5 h-11 w-full rounded-md px-3.5 text-base"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {productItems.map((item) => (
                <SelectItem key={item.value} value={item.value}>
                  {item.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <div className="mt-4">
          <Label htmlFor={id('use-case')}>
            What would you use Solmarin for?{' '}
            <span className="font-normal text-muted-foreground">(optional)</span>
          </Label>
          <Textarea
            id={id('use-case')}
            name="use_case"
            rows={3}
            maxLength={LIMITS.useCase}
            className="mt-1.5 rounded-md px-3.5 text-base"
          />
        </div>

        {hidden}

        <div ref={widgetRef} className="mt-4 min-h-[65px]" />

        {errorLine}

        <Button
          type="submit"
          size="lg"
          disabled={submitting}
          aria-busy={submitting}
          className="site-button mt-2 h-12 w-full text-base disabled:cursor-wait"
        >
          {submitting ? 'Sending...' : 'Join the waitlist'}
        </Button>
        <p className="mt-3 text-xs text-muted-foreground">
          We will email you about Solmarin, starting with the product you choose if you pick one.
          You can ask us to delete your details any time. See the{' '}
          <Link href="/privacy" className="underline">
            privacy page
          </Link>
          .
        </p>
      </form>
    </Card>
  );
}
