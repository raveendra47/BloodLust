// Which downloads BloodLust takes. No browser is needed to decide that.

/** The host of an address of the web, or nothing. */
export function hostOf(url) {
	const parsed = URL.canParse(url ?? "") ? new URL(url) : undefined;
	return /^https?:$/.test(parsed?.protocol) ? parsed.hostname : undefined;
}

/** Is this the site, or a part of it? */
export function isAt(host, site) {
	return host === site || host.endsWith(`.${site}`);
}

/** Whether one of the hosts is at a site that a person wants to have left alone. */
export function isSpared(hosts, spared) {
	return spared.some((site) => hosts.some((host) => host && isAt(host, site)));
}

/**
 * Why a download that the browser has begun stays with it, or nothing when BloodLust takes it.
 *
 * `held` is whether the key was held, `posted` whether the file is the answer to a form, which
 * nobody can ask for a second time.
 */
export function staysFor(item, settings, { held, posted }) {
	const link = hostOf(item.finalUrl || item.url);
	if (!settings.takes) return "off";
	if (!settings.key) return "unpaired";
	if (!link) return "local";
	if (held) return "held";
	if (posted) return "posted";
	// Private windows leave no traces, and a list of downloads would be one.
	if (item.incognito) return "private";
	// Whoever began it, this or another extension, wants to have it here.
	if (item.byExtensionId) return "extension";
	if (isSpared([link, hostOf(item.referrer), hostOf(item.url)], settings.spared)) return "spared";
	const size = Math.max(item.fileSize ?? -1, item.totalBytes ?? -1);
	if (size >= 0 && size < settings.smallest) return "small";
	if (settings.endings.length > 0 && !hasEnding(item, settings.endings)) return "ending";
	return undefined;
}

function hasEnding(item, endings) {
	const path = new URL(item.finalUrl || item.url).pathname;
	const names = [item.filename ?? "", path].map((name) => name.toLowerCase());
	return endings.some((ending) => names.some((name) => name.endsWith(`.${ending}`)));
}
