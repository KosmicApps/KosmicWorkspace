# KosmicApps: one home, key and website for all the apps

Status: approved. Built locally: this app's rename (step 1), KosmicMail (3) and KosmicWorkspace's
packages (5). The maintainer has renamed the GitHub organisation (2). Nothing has been pushed yet.

## Context
The maintainer wants one GitHub organisation, signing key and website for all their apps. They chose
the name KosmicApps (K for Kirk) on 30 Dec 2026 and bought `kosmicapps.com`, to be used for
everything from now on. CosmicWorkspace becomes KosmicWorkspace, and CosmicMail becomes KosmicMail,
treated as a new app: hardly anyone has downloaded it, so nothing is carried over, and the website
tells earlier users to download it again.

What was found:
- `KosmicApps`, `KosmicMail` and `KosmicWorkspace` aren't used on GitHub. `kosmicapps.com` already uses
  Cloudflare for its DNS.
- **COSMIC is System76's trademark.** Their policy forbids using it as part of another name without
  permission, and other developers' software must not seem official. A K makes that less likely but
  doesn't settle it, as names that sound alike can still be confused. It allows "for the COSMIC™
  desktop" and encourages the `cosmic-ext-` package prefix.
- **The key can be reused as it is.** Only its label says CosmicMail. The private key is in the
  maintainer's local keyring; GitHub can't give a secret back.
- **KosmicWorkspace is big.** Its browser engine compresses to about 134 MB. GitHub Pages allows
  1 GB per site and about 100 GB of downloads a month.
- Renaming an organisation redirects repository links and git remotes, frees the old name for anyone
  to take, and changes its `github.io` address.
- KosmicWorkspace began as a rebuild of a friend's app, Dock, which is marked `UNLICENSED`. The code
  is new, but its behaviour and test cases were ported.

## Names
| What | KosmicWorkspace | KosmicMail |
|---|---|---|
| Program and package | `kosmic-workspace` | `kosmicmail` |
| App ID | `com.kosmicapps.Workspace` | `com.kosmicapps.Mail` |
| GitHub | `KosmicApps/KosmicWorkspace` | `KosmicApps/KosmicMail` |

| Address | Use |
|---|---|
| `kosmicapps.com` | the website, on GitHub Pages |
| `packages.kosmicapps.com` | the apt and dnf repository, and the public key |
| `cosmicmail.app` | redirects to `kosmicapps.com` |

## Approach
### 1. Rename this app (done, local only)
Program, crate, app ID, environment variables, files and text. The maintainer's settings and sign-ins
were moved by hand after a rehearsal. The internal `dock-*` crates keep their names, and so does the
folder `~/Code/cosmic-workspace`.

### 2. Organisation
1. Maintainer: rename `CosmicMail` to `KosmicApps` in GitHub's settings, then create an empty
   `CosmicMail` organisation so nobody else can take the name and its redirects.
2. Agent: rename the repository `CosmicMail` to `KosmicMail`, and update links and remotes.

### 3. KosmicMail, as a new app
- New name, app ID, package names and links, on a branch with a pull request. The envelope icon stays.
- A new app ID means settings and accounts start empty. **That includes the maintainer's own copy**:
  they add their mail accounts again.
- It keeps the upstream credits and licence, as it's a fork of `cosmic-ext-mail`.
- Its packages remove the old `cosmicmail` package if it's there (`Conflicts` and `Replaces`, or
  `Obsoletes`), so the two never sit side by side.

### 4. Shared packages, one key
- A new repository, `KosmicApps/packages`, served by Pages at `packages.kosmicapps.com`. Its workflow
  collects the newest release of each app, signs the `.rpm` files, builds the indexes, tests
  installing in clean containers, and only then deploys. It runs by hand and once a day.
- It reuses CosmicMail's scripts, changed to take a list of apps. Adding an app means adding a line.
- The maintainer makes a new "KosmicApps Packages" key and puts it into this repository's `release`
  environment. The private key and passphrase never
  pass through the agent.
- One version of each app is kept: about 160 MB for mail and 300 MB for workspace. If that outgrows
  Pages, it can move to Cloudflare R2 at the same address.
- Every app's package carries the same repository file, and its install script puts it in place on a
  first install if it's missing. It's removed with the last app. Two apps can't both own one file.
- `packages.cosmicmail.app` is switched off once KosmicMail is out. A computer that still has
  CosmicMail would then see a warning from `apt update`; the website says how to remove it.

### 5. Publish KosmicWorkspace
- First: the GPL-3.0 licence, a README, credit to Dock, and a check of the whole history for private
  details. The maintainer asks Dock's author whether they're happy with it.
- `.deb` and `.rpm` for x86_64 with the browser engine inside, and a release workflow modelled on
  CosmicMail's: build, install in clean containers, publish.
- The browser's sandbox must work on Ubuntu 24.04 and later, which may need an AppArmor profile.
- **An ongoing duty:** a new release whenever Chromium fixes serious security holes, usually every
  few weeks. A weekly job opens an issue when a newer engine is out.

### 6. Website
- `KosmicApps/website`, served at `kosmicapps.com`. Plain HTML and CSS with no trackers, in the blue
  look of the two icons. The existing website repository is reused.
- What KosmicApps is, a card for each app with a real screenshot (no private content) and downloads,
  how to add the repository, and the key's fingerprint. It says "for the COSMIC™ desktop" and that
  KosmicApps isn't part of System76.
- A note: "Used CosmicMail? It's now KosmicMail. Please download it again", with the commands that
  remove the old app and its repository.
- Maintainer: Cloudflare DNS records for `kosmicapps.com` and `packages`, set to "DNS only", and a
  redirect rule for `cosmicmail.app`.

### Order
2, then 3 and 5 side by side up to passing trial builds, then 4, then the first releases, then 6.
The website goes live last, so it never offers a download that isn't there.

## Out of scope
- Moving CosmicMail users' accounts, settings or updates across.
- An arm64 build, AppImage or Flatpak of KosmicWorkspace.
- Contacting System76 or Dock's author: the maintainer does that.

## Acceptance criteria
- [x] This app builds, passes its lint, unit tests and scripted checks under the new name, and saved
      cookies and storage survive the move (rehearsed on throwaway folders).
- [x] The maintainer opens KosmicWorkspace and is still signed in, and calls work.
- [x] After the rename, old GitHub links redirect.
- [x] A trial run of each release workflow passes and publishes nothing (KosmicMail 52751182316,
      KosmicWorkspace 52754625525).
- [x] In clean Ubuntu, Debian and Fedora containers, both apps install together from the new
      repository, and signatures verify against
      `EF99 9463 904C E983 5979 A1B7 9128 CFF7 7CD6 A9E2`.
- [ ] Installing KosmicMail over CosmicMail 0.3.1 removes the old app, and following the website's note
      leaves no warnings from `apt update`.
- [x] The packaged KosmicWorkspace installs, starts with its sandbox on and is removed cleanly in clean
      Ubuntu 24.04 and 26.04, Debian 13 and Fedora 45 containers (`packaging/test-install.sh`).
- [x] The same on Ubuntu 24.04 with its limit on sandboxes turned on. That needs a real machine, so
      the release workflow's `sandbox-test` job does it (passed in run 52751257416).
- [x] The website works at phone and desktop widths, in light and dark, and every link resolves.
- [ ] The maintainer installs both apps from the website, and a later release arrives through the
      normal system update.

## Decisions & history
- 2026-12-30: First written for the name CosmicApps, which is taken on GitHub. The maintainer chose
  Kosmic names, bought `kosmicapps.com`, and decided KosmicMail starts from scratch.
- 2026-12-30: This replaces the names in `20261229_rename.md`. Older plans keep the old names.
- 2026-12-30: Dock's author is happy for KosmicWorkspace to be public. The maintainer emailed System76
  and renamed the GitHub organisation to `KosmicApps`.
- 2026-12-30: The planned `kosmicapps-repository` package was dropped: somebody installing a downloaded
  `.deb` doesn't have the repository yet, so apt couldn't find it.
- 2026-12-30: The packages are 129 MB (`.deb`) and 136 MB (`.rpm`), built in an Ubuntu 24.04 container.
  The `.rpm` lists its libraries by hand: the automatic list included our own `libcef.so` and
  libraries that only Ubuntu's libraries need, so Fedora refused it.
- 2026-12-30: The whole git history was searched for keys, tokens and private addresses. None found.
- 2026-12-30: The maintainer decided to forget CosmicMail, which was never promoted: no placeholder
  organisation, and a new signing key instead of the old one. The new key is RSA 4096 with no expiry.
- 2026-12-30: `KosmicApps/packages` is built and tested locally with a throwaway key: both apps install
  together on Ubuntu 26.04, and KosmicWorkspace on Debian 13 and Fedora 45.
- 2026-12-30: The maintainer chose to make everything public without waiting for System76's reply.
- 2026-12-30: Released KosmicMail 0.4.0 and KosmicWorkspace 0.1.0, published both at
  `packages.kosmicapps.com`, and put the new website live at `kosmicapps.com`. The website has no note
  about CosmicMail: the maintainer chose to forget it, as nobody was told about it.
