# Official service icons

## Context
The sidebar shows a coloured letter per app. It should show each service's official icon.
Favicons were due in Phase 2, but they are small, and some sites draw unread counts into
them. All five services publish proper SVGs, checked on 2026-12-29:

| App | Source |
|---|---|
| Gmail | `https://www.gstatic.com/images/branding/productlogos/gmail_2026/v2/web/192px.svg` |
| Calendar | `https://www.gstatic.com/images/branding/productlogos/calendar_2026/v2/web/192px.svg` |
| Meet | `https://www.gstatic.com/images/branding/productlogos/meet_2026/v2/web/192px.svg` |
| Slack | `https://a.slack-edge.com/1f40066/marketing/img/nav/logo.svg` |
| WhatsApp | `https://web.whatsapp.com/whatsapp_pwa_icon_512.svg` |

## Approach
1. Keep unmodified copies in `crates/dock/icons/`, with a README listing sources and noting
   that the logos are their owners' trademarks and not covered by this project's licence.
   They are built into the program, so nothing is downloaded at run time.
2. Pick the icon from the app's web address, so existing config files work unchanged and a
   second Gmail or Slack gets the right icon too.
3. Draw it at 32 px, in its own colours, with no coloured tile behind it. Not-yet-loaded
   apps stay faded; the active marker and the waiting dot stay as they are.
4. Apps with no built-in icon keep the coloured letter until Phase 2 adds favicons.

## Out of scope
Favicons, choosing your own icon file, badges, and Dock's own icon.

## Acceptance criteria
- All five icons are sharp at 100%, 150% and 200% scale, on dark and light themes, and
  their gradients and blurs match the originals.
- The existing `apps` config file works without edits.
- An unknown app still shows its letter.
- Unit tests cover matching addresses to icons; lint and all existing checks pass.

## As built
- Checked in the real app against a local server, at the display's 150% scale, on dark and
  light themes. Not checked at 100% or 200%.
- Those runs exposed an older bug: Dock could crash while quitting (20 of 60 quick test
  quits), because iced never stops its Wayland thread. `Dock` now shuts CEF down and exits
  as it is dropped, while the connection is still open (0 of 60).
