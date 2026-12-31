// What a person has set, and what holds until then.

import { hostOf } from "./rules.js";

export const DEFAULTS = Object.freeze({
	port: 17866,
	key: "",
	/** Take downloads over that the browser begins. */
	takes: true,
	/** In bytes. Smaller ones stay with the browser. */
	smallest: 1_000_000,
	/** Only files that end like this, or all of them when there are none. */
	endings: [],
	/** Lay a bar over videos that play. */
	bar: false,
	/** Sites whose downloads stay with the browser. */
	spared: [],
	/** The browser keeps a download while this key is held: altKey, ctrlKey, shiftKey or "". */
	hold: "altKey",
});

export async function load(api) {
	return { ...DEFAULTS, ...(await api.storage.local.get(Object.keys(DEFAULTS))) };
}

/** `.ZIP, tar.gz iso` is zip, tar.gz and iso. */
export function readEndings(text) {
	const words = text.toLowerCase().split(/[\s,;]+/);
	return unique(words.map((word) => word.replace(/^[*.]+/, "")));
}

/** Hosts, one after another, also written as whole addresses or with a star. */
export function readSites(text) {
	const words = text.split(/[\s,;]+/);
	const bare = words.map((word) => word.replace(/^[a-z]+:\/\//i, "").replace(/^(\*\.)+/, ""));
	// Browsers spell letters such as `ü`, and large ones, in their own way, and compare with that.
	return unique(bare.map((word) => hostOf(`http://${word}`)));
}

/** The key as BloodLust shows it, or `port:key` in one. */
export function readKey(text, port) {
	const [, before, key] = text.trim().match(/^(?:(\d+):)?(\S*)$/) ?? [, , ""];
	return { key, port: Number(before ?? port) };
}

function unique(words) {
	return [...new Set(words.filter(Boolean))];
}
