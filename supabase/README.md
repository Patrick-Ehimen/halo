# Supabase

Halo is offline-first: everything is saved to a local SQLite file first
(`crates/store`). When the user signs in, sessions and settings sync to this
Supabase project so they follow the user across Macs.

- `migrations/`: the Postgres schema, in Supabase CLI format. It mirrors the
  local tables in `crates/store/migrations/`, plus `user_id` and row-level
  security, so each user only ever sees their own rows.
- Sync rules: rows are upserted by `id`; the newest `updated_at` wins;
  deletes are soft (`deleted_at`) so they sync too.
  - Halo pulls first (rows changed since its last pull, per table), applies
    them locally where they're newer, then uploads rows with
    `synced_at IS NULL`. See `crates/store/src/sync.rs`.
  - The `keep_newest` trigger (migration `20261123020000`) makes the server
    keep the newer row when an older copy is upserted, so two Macs syncing at
    once can't overwrite a newer edit.
  - Device-only settings (`mini`, and `local.*` keys like sync cursors) and
    chart activity never leave the Mac.

## Setup

1. Create a Supabase project.
2. Apply the migrations: `supabase link --project-ref <ref>` then `supabase db push`.
3. Copy `.env.cloud.example` to `.env.cloud` in the repo root and fill in the
   project URL and anon key. They're read at build time. Never commit
   `.env.cloud`, and never put the service-role key in the app.
4. Sign-in uses a 6-digit code from an email, not a link. In the dashboard,
   under Authentication → Emails → Templates → **Magic Link**, put the code in
   the email, for example:

   ```html
   <h2>Your Halo sign-in code</h2>
   <p>Enter this code in Halo: <strong>{{ .Token }}</strong></p>
   <p>It expires in an hour. If you didn't ask for it, ignore this email.</p>
   ```

   Do the same for **Confirm signup**, so a first sign-in also gets a code.
   Keep email sign-ups enabled (Authentication → Sign In / Providers → Email).
   The built-in mailer only sends a few emails an hour; add SMTP before
   inviting anyone else.

## Changing the schema

Every change is a new migration here **and** a matching local migration in
`crates/store/migrations/`. Never edit an applied migration.

## Google Calendar (optional)

Halo imports the next 7 days of events from the calendars ticked in Google
Calendar, read-only, as time blocks. It needs a Google OAuth client:

1. In [Google Cloud Console](https://console.cloud.google.com/), create a
   project (or pick one) and enable the **Google Calendar API**.
2. Under Google Auth Platform → Branding / Audience, set up the consent screen.
   While it's in **Testing**, add your Google account as a test user. Google
   expires refresh tokens for apps in Testing after 7 days, so Halo will ask
   you to connect again weekly until the app is published.
3. Under Data access, add the scope
   `https://www.googleapis.com/auth/calendar.readonly`. Nothing else.
4. Under Clients, create an OAuth client of type **Desktop app**. Desktop
   clients accept any `http://127.0.0.1:<port>` redirect, which is how Halo
   receives the sign-in.
5. Put its client ID and secret in `.env.cloud` as `HALO_GOOGLE_CLIENT_ID`
   and `HALO_GOOGLE_CLIENT_SECRET`, then rebuild. (Google doesn't treat a
   desktop client's secret as confidential.)

The Google token lives in the macOS Keychain. Imported events sync to your
other Macs like any time block; disconnecting removes them everywhere.
