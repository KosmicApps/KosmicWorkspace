# KosmicWorkspace: ten more services, any website, downloads and unread counts

**Goal:** add Teams, Discord, Telegram, Google Drive, Google Chat, Outlook, Confluence, GitHub, Linear and Notion, plus any website you type in, and show unread counts. Released as 0.2.0.

## What you'll see
- **Add service** in Settings becomes a searchable list, grouped into Chat, Google, Email and Work, with official icons.
- **Add a website** asks for an address and a name. It uses the site's own icon, or a coloured letter if there isn't one.
- A website has its own sign-in, kept to its profile. Camera and microphone are off until you turn them on for that site.
- The same website can be added more than once, each with its own sign-in.
- **Move up / Move down** in Settings sets the sidebar order, and Ctrl+1 to 9 follows it.
- **Unread counts:** a small pill with the number on each service's icon, up to "99+". A dot means there is something new but the service gives no number.
- Each service has a "Show unread count" switch in Settings, on by default. The profile button shows a dot when another profile has something unread.
- **Downloads** save without asking, never overwrite a file, and show a notification when finished. Clicking it shows the file.
- **Download folder** is a setting with a folder picker. It starts as your Downloads folder, normally `~/Downloads`. If the chosen folder is missing, files go to Downloads and the notification says so.
- Existing profiles, sign-ins and settings stay as they are. New installations still start with the same five services.

## Build order
1. **Downloads.** Drive, Outlook and Teams need them. Nothing opens or runs by itself, and file names from websites are cleaned first.
2. **Service list.** One table holds each service's address, sign-in, icon and link rules, so later additions are small.
3. **Quick ones:** GitHub, Linear, Notion, Telegram and Google Chat.
4. **Any website,** the new picker and reordering.
5. **Drive and Confluence.** Drive includes Docs, Sheets and Slides. Confluence shares Jira's sign-in and web address, so links are sorted by the rest of the address.
6. **Outlook, Teams and Discord.** Outlook and Teams share a Microsoft sign-in, for both work and personal accounts. Teams and Discord may use the camera, microphone and screen sharing.
7. **Unread counts.** They come from what each page already reports: the number in its title, or the badge it sets for itself as a web app. Your messages are never read to work them out.
8. **Links between services:** a GitHub link in Slack opens in GitHub here, as Jira links do now. Links stay within the current profile.

## Risks
- **Sign-in pop-ups.** "Continue with Google" may need a real pop-up window, which the app doesn't have. I'll test this early with local pages. If it's needed, I'll add one before step 3.
- **Teams** may reject our browser or limit calls. If it does, I'll tell you what doesn't work rather than disguise the app as another browser without asking.
- **Company sign-ins** on custom websites can pass through addresses we can't predict, so some may open in your browser at first.

- **Counts differ by service.** Some may only give a dot, and some, such as Drive or Confluence, may give nothing. Services that load on first use, such as Meet, have no count until opened.

## Not included
A total count on the dock or panel icon (a good next step), streaming sites, AI assistants and the rest of the second batch, a download manager, and importing browser sign-ins.

## How we'll know it works
- Unit tests cover every service's address, sign-in sharing and link rules, plus old settings files loading unchanged.
- Scripted runs on local test pages cover downloads, adding a website, reordering, and refusing the camera to a site without permission, changing the download folder, and counts appearing, changing and clearing.
- All existing checks still pass, including clipboard, camera, media and link routing.
- My runs never use real accounts. The maintainer tries the app by hand before the release.
- README, the kosmicapps.com page and the icon credits are updated. I'll ask before releasing or publishing.

## Decided
- Downloads save without asking, to a folder set in Settings.
- Unread counts are part of this release.

## As built (2026-12-30)
- Built as planned, as version 0.2.0. "Show unread count" is called "Unread count", and moving up and down is a pair of arrows under each service's "Position".
- **Sign-in windows were needed**, so the app has them now. They open over the page with the site's address above them. Teams, Discord, Slack and Meet don't get one for their own call windows: those stay in the page, where the camera and microphone controls work.
- Removing a website also removes its sign-in. Removing a built-in service still keeps it.
- Checked with local stand-ins for every site: unit tests, the clipboard, camera, media and shell checks (which now cover downloads, badges, site icons and sign-in windows), and scripted runs of the app for the rest. They include a missing download folder, one that can't be written to, and settings saved by 0.1.0.
- Not checked automatically: the folder picker, and clicking a download's notification, as both need the real desktop. The maintainer checked the app by hand and approved the release.

### After the first try
- **Light and dark.** Websites set to follow the system were always light, because off-screen browsers don't read the desktop's setting. They're now told at start and whenever it changes. An app opened for the first time after a change has a blank page before its first one in its history.
- **Right-click an icon** for "Go to home page", also Alt+Home. It's off during a call, as it would hang up.
- 2026-12-30: Released 0.2.0, published it at `packages.kosmicapps.com` and updated kosmicapps.com.
