import type { Metadata } from 'next';
import type { ReactElement } from 'react';
import { contactEmail } from '@/lib/contact';
import { pageMetadata } from '@/lib/metadata';

export const metadata: Metadata = pageMetadata({
  title: 'Privacy',
  description:
    'What the Solmarin website and app send or collect, and how to delete your waitlist details.',
  path: '/privacy',
});

// Rendered per request so CONTACT_EMAIL is read from the Worker env at runtime.
export const dynamic = 'force-dynamic';

export default function PrivacyPage(): ReactElement {
  const email = contactEmail();
  return (
    <div className="px-5 pt-14 pb-20 sm:px-8 sm:pt-20 sm:pb-28">
      <div className="mx-auto max-w-3xl">
        <h1 className="display-1 mt-3">Privacy</h1>
        <p className="lead mt-6">
          Solmarin's controls work offline without an account. On Windows, the app checks GitHub for
          updates after startup and once a day while it is running. You can turn these checks off.
          These checks send no IDs or usage data. GitHub sees your IP address when the app connects.
          On Mac, you install updates by hand.
        </p>

        <h2 className="mt-14 font-display text-2xl font-semibold tracking-tight sm:text-3xl">
          Visiting the site
        </h2>
        <p className="mt-3 text-base text-muted-foreground sm:text-lg">
          When a download starts, we count the operating system, app version, the referring
          website's host and the source tag in the link, if provided. When you join the waitlist, we
          count the product choice and the source tag, without your email. Neither count includes
          your IP address. These counts go to Cloudflare Analytics Engine.
        </p>

        <p className="mt-3 text-base text-muted-foreground sm:text-lg">
          Your appearance choice is saved in this browser.
        </p>

        <h2 className="mt-14 font-display text-2xl font-semibold tracking-tight sm:text-3xl">
          The waitlist
        </h2>
        <p className="mt-3 text-base text-muted-foreground sm:text-lg">
          If you join the waitlist we store:
        </p>
        <ul className="mt-3 list-disc space-y-1.5 pl-6 text-base text-muted-foreground marker:text-primary sm:text-lg">
          <li>your email address</li>
          <li>your product choice, if you made one</li>
          <li>your answer to &ldquo;What would you use Solmarin for?&rdquo;, if you wrote one</li>
          <li>
            the campaign tags in your link (source, medium and campaign) and the referring page
            address your browser provides, if available
          </li>
          <li>the time you signed up</li>
        </ul>
        <p className="mt-3 text-base text-muted-foreground sm:text-lg">
          We store these details in Cloudflare D1 and use them only to contact you about Solmarin.
          We never sell them or share them for advertising.
        </p>

        <h2 className="mt-14 font-display text-2xl font-semibold tracking-tight sm:text-3xl">
          Your IP address
        </h2>
        <p className="mt-3 text-base text-muted-foreground sm:text-lg">
          The sign-up form uses Cloudflare Turnstile to check for bots. It usually loads when the
          form nears the visible part of the page. Cloudflare receives your IP address and browser
          details when it loads. When you submit the form, we send your IP address to Turnstile to
          verify the check and use it to limit sign-ups. We do not save your IP address in the
          waitlist.
        </p>

        <h2 className="mt-14 font-display text-2xl font-semibold tracking-tight sm:text-3xl">
          Deleting your data
        </h2>
        <p className="mt-3 text-base text-muted-foreground sm:text-lg">
          To have your waitlist entry deleted, email us and ask for deletion.{' '}
          {email ? (
            <a href={`mailto:${email}`} className="text-primary underline">
              {email}
            </a>
          ) : (
            'Contact details will be published here before launch.'
          )}
        </p>
      </div>
    </div>
  );
}
