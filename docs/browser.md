# BloodLust in the browser

The extension hands downloads from your browser to BloodLust. It is tested with Chromium 159 and
Firefox 153. Chromium has to be at least version 121 and Firefox 128; the browsers built on them
should work, too.

It talks to BloodLust on this computer and to nobody else. See the [privacy policy](privacy.md).

## Install it

- **Chrome, Edge, Brave, Opera, Vivaldi:** install from the
  [Chrome Web Store](https://chromewebstore.google.com/detail/bloodlust/<CWS_EXTENSION_ID>).
- **Firefox:** install from
  [Firefox Add-ons](https://addons.mozilla.org/firefox/addon/<AMO_SLUG>/).

### Manual install (offline / developer builds)

If you prefer not to use a browser store, download `browser-extension-chromium.zip` or
`browser-extension-firefox.zip` from the
[releases](https://github.com/yappologistic/BloodLust/releases) and unpack it into a folder that
you keep.

**Chromium and its relatives**

1. Open `chrome://extensions`.
2. Turn on "Developer mode".
3. Press "Load unpacked" and choose the folder.

**Firefox**

1. Open `about:debugging#/runtime/this-firefox`.
2. Press "Load Temporary Add-on" and choose `manifest.json` in the folder.

Firefox forgets an extension that was loaded like this when it closes. Install from Firefox
Add-ons to keep it permanently.

## Pair it

1. In BloodLust, open Settings, turn on "Browser" and copy the key.
2. The settings of the extension open by themselves after it was installed. Later you find them
   behind its button, under "Settings".
3. Paste the key and press "Pair".

The key looks like `17866:3f9c…`: the number is the port. Whoever has the key can add downloads, so
treat it like a password.

## What it does

- **Takes downloads over.** The cookies that you have for the site of the file go along, and no
  others.
- **Leaves some to the browser:** files smaller than 1 MB, answers to a form, private windows, and
  whatever you exclude in its settings by ending or site. To keep a single download in the browser,
  hold <kbd>Alt</kbd> while you click.
- **Adds to the menu** of the right mouse button: a link, a picture, a video, the links you have
  selected, or all links on the page.
- **Lists video, music and streams** that the page has loaded, behind its button. There you also see
  what is running, and can pause it.

When BloodLust is not running, the browser downloads as usual and the button shows an exclamation
mark.

## Good to know

- The browser gives up its own download as soon as BloodLust has heard of the link, and BloodLust asks
  the server once more. A link that works only once is used up by then. Keep such a download in the
  browser with <kbd>Alt</kbd>.
- When BloodLust answers too late, or the browser is done before it could be told to stop, you may have
  the file twice.
- Many players put a video together in the page, and it has no address of its own. BloodLust takes the
  stream behind it if the page has loaded exactly one. Otherwise look behind the button.

## When something is wrong

| The extension says | What helps |
|---|---|
| BloodLust is not running | Start BloodLust, and check that "Browser" is on in its settings. |
| BloodLust does not answer | It is very busy. Look whether the download is in its list before you try again. |
| BloodLust does not know this browser | The key is not the right one. Copy it again and pair once more. |
| The browser has not let BloodLust see any sites yet | Press "Allow it" in the settings of the extension. |