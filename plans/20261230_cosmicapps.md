# CosmicApps: one home, key and website for all the apps

Status: waiting for approval. Nothing outside this repository has been changed.

## Context
CosmicMail is public under the GitHub organisation `CosmicMail`, with a release workflow that builds,
signs and publishes apt and dnf packages. CosmicWorkspace is the second app, and isn't published yet.
The maintainer wants one organisation for both, called CosmicApps, the same signing key for every
app, and a website such as `cosmicapps.kirkdiamond.com` run by GitHub Pages.

What was found (30 Dec 2026):
- **The GitHub name `CosmicApps` is taken.** Somebody registered the organisation in 2019 and it has no
  public repositories or members. `cosmic-apps` is taken too. `CosmicAppsHQ`, `CosmicAppsDev` and
  `getcosmicapps` were free.
- **COSMIC is System76's trademark.** Their policy says it must not be "used as part of another
  trademark or logo without prior written permission", and that other developers' software must not
  imply it's official. It encourages the `cosmic-ext-` package prefix and the words "for the COSMIC™
  desktop". A collection called CosmicApps sounds more official than one app does. Permission is
  asked for at trademark@system76.com.
- **The key can be reused as it is.** Nothing in it is tied to one app except its label, "CosmicMail
  Packages". The private key is in the maintainer's local keyring; GitHub can't give a secret back.
- **CosmicWorkspace is big.** The browser engine alone compresses to about 134 MB (CosmicMail's
  packages are about 40 MB). GitHub Pages allows 1 GB per site, and about 100 GB of downloads a month.
- **Renaming an organisation:** repository links and git remotes redirect. The old name is freed for
  anyone to take, the old profile page stops working, and API requests using the old name fail.
- `packages.cosmicmail.app` points at `cosmicmail.github.io`, and installed copies of CosmicMail
  update from it, so it must keep working.
- CosmicWorkspace began as a rebuild of a friend's app, Dock, which is marked `UNLICENSED`. The code
  is new, but its behaviour and test cases were ported.

## Approach
`ORG` below is the chosen GitHub name. Suggested: `CosmicAppsHQ`, with "CosmicApps" as its display name.

### 1. Organisation
1. Maintainer: rename the organisation to `ORG` in GitHub's settings, then straight away create a new,
   empty organisation called `CosmicMail`, so nobody else can take the name and its redirects.
2. Maintainer: in Cloudflare, point `packages.cosmicmail.app` at `ORG.github.io`.
3. Agent: check that both Pages sites, their certificates, the `release` environment and its secrets
   survived. Update the links in the three repositories through pull requests.
4. The CosmicMail AppImage has the old name in its update address, so an old AppImage may stop finding
   updates. The next CosmicMail release carries the new address.

### 2. Shared packages, same key
- A new repository, `ORG/packages`, served by Pages at **`packages.kirkdiamond.com`**. It holds no
  packages in git. Its workflow collects the newest release of each app, signs the `.rpm` files,
  builds the apt and dnf indexes, tests installing in clean containers, and only then deploys.
- It reuses CosmicMail's scripts, changed to take a list of apps. Adding an app means adding a line.
- The maintainer puts the existing key into that repository's `release` environment. The private key
  and passphrase never pass through the agent.
- It keeps one version of each app: about 160 MB for CosmicMail and 300 MB for CosmicWorkspace. If it
  outgrows Pages, it can move to Cloudflare R2 (10 GB free, no charge for downloads) at the same
  address, with nothing to change on people's computers.
- It runs when started by hand and once a day, so no token has to be shared between repositories.
- **CosmicMail's own repository stays exactly as it is.** Its users have nothing to do, and the two
  can be used together because the key is the same.

### 3. Publish CosmicWorkspace
- Before going public: add the GPL-3.0 licence and a README, credit Dock, and check the whole history
  for private details. The maintainer asks Dock's author whether they're happy with it.
- `.deb` and `.rpm` for x86_64, with the browser engine inside, in `/usr/lib/cosmic-workspace`. The
  package is named `cosmic-ext-workspace`, as System76 asks; the app is still called CosmicWorkspace.
  It says "for the COSMIC™ desktop", and that it isn't made by System76.
- Installing it adds `packages.kirkdiamond.com`, so updates arrive with the system's own.
- A release workflow modelled on CosmicMail's: build, install in clean containers, publish.
- The browser's sandbox must work on Ubuntu 24.04 and later, which restrict it by default. That may
  need an AppArmor profile in the package.
- **An ongoing duty:** the app contains a browser, so it needs a new release whenever Chromium fixes
  serious security holes, usually every few weeks. A weekly job opens an issue when a newer engine
  is out.

### 4. Website
- A new repository, `ORG/website-apps`, served by Pages at **`cosmicapps.kirkdiamond.com`**. Plain
  HTML and CSS like CosmicMail's site, with no trackers and the same blue look.
- One page: what CosmicApps is, a card for each app with its icon, a real screenshot (no private
  content) and downloads, how to add the repository, and the key's fingerprint.
- `cosmicmail.app` stays as CosmicMail's own site, and the two link to each other.
- Maintainer: two Cloudflare records, `cosmicapps` and `packages`, both CNAME to `ORG.github.io`,
  set to "DNS only".

### Order
1, then 3 up to a passing trial build, then 2, then 4, then the first public release. The website
goes live last, so it never offers a download that isn't there.

## Out of scope
- A new key, or changing the existing key's fingerprint.
- Moving CosmicMail's users to the new repository, or closing `packages.cosmicmail.app`.
- An arm64 build, AppImage or Flatpak of CosmicWorkspace. They can follow.
- Contacting System76, the holder of `CosmicApps`, or Dock's author: the maintainer does that.

## Acceptance criteria
- [ ] After the rename, `packages.cosmicmail.app` and `cosmicmail.app` work over HTTPS, `apt update`
      with CosmicMail's installed source file has no warnings, and old GitHub links redirect.
- [ ] A trial run of each release workflow passes with a throwaway key and publishes nothing.
- [ ] In clean Ubuntu, Debian and Fedora containers, both apps install from the new repository, and
      signatures verify against fingerprint `1BFD A262 1E66 268C C40B 5897 99E9 2300 A7CC 54AC`.
- [ ] An app installed from the package starts with its sandbox on, on Ubuntu 24.04 and Fedora.
- [ ] A system with CosmicMail's own repository and the new one updates without conflicts.
- [ ] The website works at phone and desktop widths, in light and dark, and every link resolves.
- [ ] The maintainer installs CosmicWorkspace from the website on their own computer, and a later
      release arrives through the normal system update.

## Questions for the maintainer
1. Which GitHub name?
2. Ask System76 first? Suggested: yes, before renaming, as a later change of name would mean doing
   all of this twice.
3. Is Dock's author happy for CosmicWorkspace to be published under the GPL?

## Decisions & history
- 2026-12-30: Written after reading CosmicMail's workflow, packaging scripts and package repository
  plan, GitHub's rename and Pages documentation, Cloudflare's R2 prices and System76's policy.
