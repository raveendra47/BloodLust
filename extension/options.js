import { Door, inWords } from "./lib/door.js";
import { load, readEndings, readKey, readSites } from "./lib/settings.js";

const api = globalThis.browser ?? globalThis.chrome;
const at = (selector) => document.querySelector(selector);
const SITES = { origins: ["http://*/*", "https://*/*"] };
const MEGABYTE = 1_000_000;

const settings = await load(api);
const keep = (values) => api.storage.local.set(values);

at("#key").value = settings.key;
at("#port").value = settings.port;
at("#takes").checked = settings.takes;
at("#bar").checked = settings.bar;
at("#smallest").value = settings.smallest / MEGABYTE;
at("#endings").value = settings.endings.join(", ");
at("#spared").value = settings.spared.join("\n");
at("#hold").value = settings.hold;

at("form").onsubmit = async (event) => {
	event.preventDefault();
	const { key, port } = readKey(at("#key").value, at("#port").value);
	at("#key").value = key;
	at("#port").value = port;
	await keep({ key, port });
	await tryKey({ key, port });
};
at("#takes").onchange = ({ target }) => keep({ takes: target.checked });
at("#bar").onchange = ({ target }) => keep({ bar: target.checked });
at("#hold").onchange = ({ target }) => keep({ hold: target.value });
at("#smallest").onchange = ({ target }) => {
	// Empty, or no number at all, is no limit.
	const bytes = Math.max(0, Math.round((target.valueAsNumber || 0) * MEGABYTE));
	target.value = bytes / MEGABYTE;
	return keep({ smallest: bytes });
};
at("#endings").onchange = ({ target }) => {
	const endings = readEndings(target.value);
	target.value = endings.join(", ");
	return keep({ endings });
};
at("#spared").onchange = ({ target }) => {
	const spared = readSites(target.value);
	target.value = spared.join("\n");
	return keep({ spared });
};

// Firefox lets people take this back at any time.
at("#access").hidden = await api.permissions.contains(SITES);
at("#access button").onclick = async () => {
	at("#access").hidden = await api.permissions.request(SITES);
};

if (settings.key) await tryKey(settings);

async function tryKey(way) {
	const say = (words, name) => {
		at("#state").textContent = words;
		at("#state").className = name;
	};
	if (!way.key) {
		say("Paste the key first.", "wrong");
		return;
	}
	try {
		await new Door(way).downloads();
		say("Paired. BloodLust takes downloads over from now on.", "fine");
	} catch (error) {
		say(inWords(error), "wrong");
	}
}
