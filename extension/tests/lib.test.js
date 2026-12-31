import assert from "node:assert/strict";
import test from "node:test";

import { Door, inWords } from "../lib/door.js";
import { media, withFound } from "../lib/found.js";
import { referrer, usable, withSecrets } from "../lib/links.js";
import { staysFor } from "../lib/rules.js";
import { DEFAULTS, load, readEndings, readKey, readSites } from "../lib/settings.js";
import { inOrder, progress, size, state } from "../lib/words.js";
import { browser } from "./browser.js";

const ITEM = { url: "https://a.org/x/castle.tar.gz?a=b", referrer: "https://b.org/", totalBytes: 2_000_000 };

test("each rule keeps what it is for, and nothing else", () => {
	const paired = { ...DEFAULTS, key: "k" };
	const no = { held: false, posted: false };
	const stays = (item, settings, more) => staysFor({ ...ITEM, ...item }, { ...paired, ...settings }, { ...no, ...more });
	assert.equal(stays(), undefined);
	assert.equal(stays({}, { takes: false }), "off");
	assert.equal(stays({}, { key: "" }), "unpaired");
	assert.equal(stays({ url: "blob:https://a.org/1" }), "local");
	assert.equal(stays({ url: "data:text/plain,a" }), "local");
	assert.equal(stays({}, {}, { held: true }), "held");
	assert.equal(stays({}, {}, { posted: true }), "posted");
	assert.equal(stays({ incognito: true }), "private");
	assert.equal(stays({ byExtensionId: "x" }), "extension");
	for (const spared of ["a.org", "b.org", "org"]) assert.equal(stays({}, { spared: [spared] }), "spared");
	assert.equal(stays({ finalUrl: "https://c.org/" }, { spared: ["a.org"] }), "spared");
	for (const spared of ["x.a.org", "rg", "c.org"]) assert.equal(stays({}, { spared: [spared] }), undefined);
	assert.equal(stays({ totalBytes: 999_999 }), "small");
	assert.equal(stays({ totalBytes: 999_999, fileSize: 1_000_000 }), undefined);
	assert.equal(stays({ totalBytes: -1 }), undefined);
	assert.equal(stays({}, { endings: ["zip", "iso"] }), "ending");
	assert.equal(stays({}, { endings: ["tar.gz"] }), undefined);
	assert.equal(stays({ filename: "a.ISO" }, { endings: ["iso"] }), undefined);
	assert.equal(stays({ filename: "miso" }, { endings: ["iso"] }), "ending");
});

test("the bar over videos waits until a person turns it on, also after an update", async () => {
	const { storage } = browser({ settings: { takes: true, hold: "altKey" } });
	assert.equal((await load({ storage })).bar, false);
	await storage.local.set({ bar: true });
	assert.equal((await load({ storage })).bar, true);
});

test("lists are read in every way people write them", () => {
	assert.deepEqual(readEndings(" .ZIP, *.tar.gz;iso\niso ,"), ["zip", "tar.gz", "iso"]);
	assert.deepEqual(readSites("https://A.org/x *.b.org, c.org:81"), ["a.org", "b.org", "c.org"]);
	// Browsers name a host in the way that the name system knows it.
	const [site] = readSites("https://Bücher.example/x");
	assert.equal(staysFor({ url: "https://www.bücher.example/a.zip" }, { ...DEFAULTS, key: "k", spared: [site] }, {}), "spared");
	assert.deepEqual(readSites("HTTPS://ΟΣ。gr/a"), [new URL("https://ΟΣ。gr/a").hostname]);
	assert.deepEqual(readSites("[::1]:80 a_b.org 10.0.0.1"), ["[::1]", "a_b.org", "10.0.0.1"]);
	assert.deepEqual(readKey(" abc ", 5), { key: "abc", port: 5 });
	assert.deepEqual(readKey("17000:abc", 5), { key: "abc", port: 17000 });
});

test("a server learns no more of the page than from the browser", () => {
	const page = "https://me:secret@a.org/list?x#part";
	assert.equal(referrer("https://a.org/f", page), "https://a.org/list?x");
	assert.equal(referrer("https://b.org/f", page), "https://a.org/");
	assert.equal(referrer("http://a.org/f", page), "");
	assert.equal(referrer("https://a.org/f", "about:blank"), "");
	assert.equal(referrer("https://a.org/f", ""), "");
});

test("each link has the cookies of its own site", async () => {
	const cookies = {
		"a.org": [
			{ name: "a", value: "1", path: "/" },
			{ name: "b", value: "2", path: "/deep" },
			{ name: "", value: "3", path: "/" },
		],
	};
	const api = browser({ cookies });
	const wishes = ["https://a.org/deep/1", "https://b.org/2"].map((url) => ({ url }));
	const links = await withSecrets(api, wishes, { agent: "Me" });
	const agent = { name: "User-Agent", value: "Me" };
	assert.deepEqual(links, [
		{ url: "https://a.org/deep/1", name: "", page: "", headers: [agent, { name: "Cookie", value: "b=2; a=1; 3" }] },
		{ url: "https://b.org/2", name: "", page: "", headers: [agent] },
	]);
});

test("what cannot be loaded is no wish, and what is too much is counted", () => {
	const wishes = (urls) => urls.map((url) => ({ url }));
	const mixed = wishes(["https://a.org/1", "javascript:3", "blob:https://a.org/1", undefined, "https://a.org/1", "https://a.org/2"]);
	assert.deepEqual(usable(mixed), { wishes: wishes(["https://a.org/1", "https://a.org/2"]), left: 0 });
	assert.deepEqual(usable(wishes(["ftp://a.org/1", "sftp://a.org/1"])), { wishes: wishes(["ftp://a.org/1"]), left: 0 });
	const many = wishes(Array.from({ length: 2003 }, (_, at) => `https://a.org/${at}`));
	assert.deepEqual(usable([...many, ...many]), { wishes: many.slice(0, 2000), left: 3 });
});

test("films and music are told from their pieces and from noise", () => {
	const seen = (url, headers = {}, statusCode = 200) => {
		const responseHeaders = Object.entries(headers).map(([name, value]) => ({ name, value }));
		return media({ url, statusCode, responseHeaders });
	};
	const video = { "Content-Type": "video/mp4" };
	assert.deepEqual(seen("https://a.org/a%20b.mp4", { ...video, "Content-Length": "200000" }), {
		url: "https://a.org/a%20b.mp4",
		kind: "video",
		size: 200_000,
		name: "a b.mp4",
	});
	const part = { ...video, "content-length": "10", "content-range": "bytes 0-9/300000" };
	assert.equal(seen("https://a.org/%zz", part, 206).size, 300_000);
	assert.equal(seen("https://a.org/x", { "Content-Type": "application/x-mpegURL; charset=utf-8" }).kind, "stream");
	assert.equal(seen("https://a.org/x.m3u8?y").kind, "stream");
	assert.equal(seen("https://a.org/x", { "Content-Type": "audio/mpeg" }).kind, "audio");
	assert.equal(seen("https://a.org/click", { "Content-Type": "audio/mpeg", "Content-Length": "900" }), undefined);
	assert.equal(seen("https://a.org/1.ts", { "Content-Type": "video/mp2t" }), undefined);
	assert.equal(seen("https://a.org/1.m4s", video), undefined);
	assert.equal(seen("https://a.org/1.mp4", video, 404), undefined);
	assert.equal(seen("https://a.org/1", { "Content-Type": "text/html" }), undefined);
	assert.equal(seen("https://a.org/1"), undefined);
});

test("the list of a tab has each thing once and stays short", () => {
	const one = { url: "https://a.org/a?t=1" };
	const list = withFound([], one);
	assert.equal(withFound(list, { ...one }), list);
	const newer = { url: "https://a.org/a?t=2" };
	assert.deepEqual(withFound(list, newer), [newer]);
	let many = [];
	for (let at = 0; at < 100; at += 1) many = withFound(many, { url: `https://a.org/${at}` });
	assert.equal(many.length, 50);
});

test("the door says why it did not open", async () => {
	const ask = (status) => new Door({ port: 5, key: "k" }, async () => new Response("[]", { status })).downloads();
	assert.deepEqual(await ask(200), []);
	for (const [status, words] of [
		[401, /does not know this browser/],
		[403, /does not know this browser/],
		[429, /busy/],
		[500, /HTTP 500/],
	]) {
		await assert.rejects(ask(status), (error) => words.test(inWords(error)));
	}
});

test("a door that opens too late may have heard, and one that is shut has not", async () => {
	const fails = (error) => new Door({ port: 5, key: "k" }, async () => Promise.reject(error));
	const late = fails(new DOMException("", "TimeoutError"));
	const words = async (asked) => inWords(await asked.catch((error) => error));
	assert.equal(await words(late.offer([])), "BloodLust does not answer. It may have the link all the same.");
	assert.equal(await words(late.downloads()), "BloodLust does not answer.");
	assert.equal(await words(fails(new TypeError("refused")).offer([])), "BloodLust is not running.");
	const stream = new ReadableStream({ start: (rest) => rest.error(new DOMException("", "TimeoutError")) });
	const half = new Door({ port: 5, key: "k" }, async () => new Response(stream));
	assert.equal(await words(half.downloads()), "BloodLust does not answer.");
});

test("the popup shows what moves first, and in words", () => {
	const list = ["paused", "finished", "running", "failed", "waiting"].map((status) => ({ status }));
	assert.deepEqual(inOrder(list).map(state), ["Downloading", "Paused", "Waiting for its turn"]);
	assert.equal(inOrder(Array(100).fill({ status: "waiting" })).length, 30);
	const words = [0, 999, 1000, 1_550_000, 123_456_789, 5e15].map(size);
	assert.deepEqual(words, ["0 B", "999 B", "1.0 KB", "1.6 MB", "123 MB", "5000 TB"]);
	assert.equal(progress({ done: 1_500_000, size: 3_000_000 }), "1.5 MB of 3.0 MB");
	assert.equal(progress({ done: 5, size: null }), "5 B");
});
