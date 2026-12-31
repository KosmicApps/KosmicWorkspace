<div align="center">
  <img src="data/kosmic-workspace.svg" width="140" alt="KosmicWorkspace logo: two blue windows, the front one showing a ringed planet" />
  <h1>KosmicWorkspace</h1>
  <p>Your web apps side by side in one window, for the COSMIC™ desktop.</p>
</div>

KosmicWorkspace keeps Slack, Gmail, WhatsApp, GitHub and any other website you use together in one
native window, with an icon for each down the side. It's built in Rust with
[libcosmic](https://github.com/pop-os/libcosmic), and shows pages with Chromium's engine through
[CEF](https://github.com/chromiumembedded/cef).

- **16 services, and any website:** Slack, Microsoft Teams, Discord, Telegram, WhatsApp, Gmail,
  Google Calendar, Meet, Drive, Google Chat, Outlook, Jira, Confluence, GitHub, Linear and Notion.
  Add any other website by its address, with a sign-in of its own.
- **Unread counts** on each icon, for apps that say how much is unread.
- **Profiles:** Work and Personal, for example, each with its own services and sign-ins.
- **Links go where they belong:** a Jira ticket in a Slack message opens in Jira, in the same window.
  Everything else opens in your browser.
- **Sleep** frees the memory of an app you aren't using, from its right-click menu or the status bar.
  Apps can also go to sleep by themselves after 3 minutes in the background. A sleeping app can't
  notify you, and a click wakes it where you left it.
- **Know when you're live:** the status bar shows which app is using your camera, microphone or screen.
- **Calls and screen sharing** work through COSMIC's own picker.
- **Light or dark** along with your desktop, for websites that follow it.
- **Downloads** go to a folder you choose, and never replace a file that's there.
- **Desktop notifications,** which you can turn off for each app.

It's an early version. Right-clicking inside a page doesn't open a menu yet.

## Install

Packages are for 64-bit PCs (x86_64). The browser engine is included, so they're about 150 MB.

Download the package for your system from the latest
[release](https://github.com/KosmicApps/KosmicWorkspace/releases/latest), then:

```sh
sudo apt install ./kosmic-workspace_*.deb       # Pop!_OS, Ubuntu 24.04 or newer, Debian 13 or newer
sudo dnf install ./kosmic-workspace-*.rpm       # Fedora
```

This also adds the KosmicApps package repository, so new versions arrive with your normal updates.
Keep it up to date: updates include Chromium's security fixes.

## Build from source

You need Rust from [rustup](https://rustup.rs) and [just](https://github.com/casey/just). On
Pop!_OS, Ubuntu or Debian:

```sh
sudo apt install build-essential cmake pkg-config libglib2.0-dev libxkbcommon-dev libwayland-dev \
  libssl-dev libfontconfig-dev libfreetype-dev libudev-dev libegl-dev libnss3-dev \
  libatk1.0-dev libatk-bridge2.0-dev libatspi2.0-dev libcups2-dev libxcomposite-dev \
  libxdamage-dev libxfixes-dev libxrandr-dev libgbm-dev libpango1.0-dev libcairo2-dev \
  libasound2-dev libdbus-1-dev
just cef        # once: downloads CEF to ~/.local/share/cef (1.6 GB unpacked)
just run
```

`just check` runs the lint and unit tests. `just install` installs it for your user only, and
`just stage deb rpm` builds the packages in `dist/`.

## Privacy

KosmicWorkspace has no servers, accounts or tracking of its own. It connects to the services you
add, and Chromium fetches its own component and safety updates from Google. Your sign-ins stay in
`~/.local/share/kosmic-workspace`. Unread counts come from a page's title or the badge it sets,
never from your messages.

## Credits and licence

KosmicWorkspace began as a rebuild of Dock, a friend's Electron app, and is published with their
blessing. It's free software under the [GNU General Public License v3.0](LICENSE). CEF and Chromium
have their own licences, which come with the packages.

COSMIC is a trademark of System76. KosmicWorkspace is an independent project, and isn't affiliated
with or endorsed by System76. The names and logos of the services are trademarks of their owners,
who aren't involved either.
