# Clipboard bridge: text, rich text and images

**Goal:** copy and paste work between web apps and every other app, including pasting a screenshot into Slack or WhatsApp.
**Cause:** CEF's headless backend keeps a private clipboard. Copying inside a page works; nothing crosses to COSMIC.

## Approach
- Keep Chromium's own copy and paste, and sync its private clipboard with the system one. Pages then get real paste events, so rich editors should behave normally.
- Sync through a small hidden helper page that Dock owns, using `navigator.clipboard.read()` and `write()`. Web apps never see the bridge.
- On the system side, use libcosmic's `Clipboard::read_data` and `write_data`, which our widget already receives in `update` (`widget.rs`) and which handle any MIME type.
- Formats: `text/plain`, `text/html` and `image/png`. Convert other image types to PNG.

## Steps
1. **Prove the helper (go/no-go).** Check that the private clipboard is shared between browsers and profiles, and that a hidden page can read and write it without taking focus from the visible one.
2. **Paste in.** On Ctrl+V or Ctrl+Shift+V, hold the key, read the system clipboard, load it through the helper, then release the key to the page. If loading fails or times out, drop the paste and log it, so old content is never pasted.
3. **Copy out.** After Ctrl+C or Ctrl+X, read the helper and write the result to the system clipboard. Skip it if nothing changed.
4. **Copy buttons.** Detect pages' own copies (`navigator.clipboard.write`, `writeText`, `execCommand('copy')`) with a shim that only signals "clipboard changed". Accept it only just after a click or key press in that view.
5. **Images.** Add PNG both ways, with a size cap (suggest 20 MB) and a log message when something is too big.
6. **Tests and docs.** Unit-test format choice, conversion and the cap. Add an image paste box and a Copy button to the test page. Update the findings doc.

**If step 1 fails:** use an in-page shim that sends the page a synthetic `paste` event with the text or image attached. It needs its own text insertion, and some sites may ignore untrusted events, so I'd check with you before switching.

## Risks
- Privacy: the system clipboard is read only when you paste, never in the background. A site allowed to read the clipboard could still see the last thing synced, so Phase 2 permissions must cover that.
- Reading from a slow app could briefly freeze the window, because libcosmic's read is synchronous. I'll measure it with a large screenshot.
- Automated runs would overwrite your clipboard, so they'll use a fake one. Real clipboard checks are yours, by hand.

## You check by hand
- Text both ways with Text Editor and a terminal, plus Ctrl+X and accents or emoji.
- A COSMIC screenshot pasted into the test page, then Slack or WhatsApp; an image copied from a page into another app.
- Formatted text from a page into LibreOffice, and a site's own Copy button.

## Not included
Middle-click paste, copying files from COSMIC Files, drag and drop, the right-click menu (Phase 2), and `alert()` dialogs (separate Phase 1 item).

## As built (24 Dec)
- Approved and built in one go. Step 1 passed, so the fallback wasn't needed.
- Step 4 uses Chromium's `clipboardchange` event instead of a shim in every page.
- Images go through the helper's private address, and Chromium does the PNG conversion, so there is no new image dependency.

## Decisions for you
- Build this now, or finish the WhatsApp and Google sign-in checks first? I suggest step 1 now and the rest after the gate, since a failed sign-in could change the whole plan.
- On approval I'll save this as `plans/20261224_clipboard_bridge.md` and add it to Phase 1 of the build plan.
