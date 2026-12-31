import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const bar = await readFile(new URL("../bar.js", import.meta.url), "utf8");

/** Only as much of a page as the bar needs. */
class HTMLElement {
	style = { all: {}, setProperty: (name, value) => (this.style.all[name] = value) };
	append() {}
	remove() {}
	setAttribute() {}
	addEventListener(_, act) {
		this.press = () => act({ isTrusted: true });
	}
	matches = () => false;
	querySelector = () => null;
	attachShadow = () => new HTMLElement();
}

class HTMLVideoElement extends HTMLElement {
	isConnected = true;
	currentSrc = "https://a.org/film.mp4";
	checkVisibility = () => true;
	getBoundingClientRect = () => ({ left: 0, right: 640, top: 0, bottom: 360, width: 640, height: 360 });
}

/** A page with the bar in it: what it has asked the background, and what it has laid over the page. */
function page({ root = new HTMLElement(), fullscreenElement = null, answers, clock = Date } = {}) {
	const [asked, laid, made, listeners] = [[], [], [], {}];
	const make = () => made[made.push(new HTMLElement()) - 1];
	root.append = (one) => laid.push(one);
	const document = {
		documentElement: root,
		fullscreenElement,
		createElement: make,
		createElementNS: () => new HTMLElement(),
	};
	const sendMessage = async (what) => {
		asked.push(what);
		await answers?.shift();
		return [{ url: what.playing, name: "film.mp4", size: "" }];
	};
	runInNewContext(bar, {
		HTMLElement,
		HTMLVideoElement,
		document,
		Date: clock,
		chrome: { runtime: { id: "own", sendMessage } },
		addEventListener: (name, listener) => (listeners[name] = listener),
		requestAnimationFrame: () => {},
	});
	const settled = () => new Promise((next) => setImmediate(next));
	const plays = (target, isTrusted = true) => {
		listeners.playing({ target, isTrusted });
		return settled();
	};
	const points = () => {
		listeners.pointermove({ target: root, clientX: 9, clientY: 9 });
		return settled();
	};
	const close = () => made.findLast(({ className }) => className === "close").press();
	return { asked, laid, plays, points, close };
}

test("the bar comes with a video that plays, and reads from the left on every page", async () => {
	const { asked, laid, plays } = page();
	await plays(new HTMLVideoElement());
	assert.equal(asked.length, 1);
	assert.equal(laid.length, 1);
	assert.equal(laid[0].style.all.direction, "ltr");
});

test("nothing is asked for a video that a script only says is playing", async () => {
	const { asked, plays } = page();
	await plays(new HTMLVideoElement(), false);
	assert.deepEqual(asked, []);
});

test("nothing is asked or laid over a video that fills the screen, or in a picture", async () => {
	for (const where of [{ fullscreenElement: {} }, { root: {} }]) {
		const { asked, laid, plays, points } = page(where);
		await plays(new HTMLVideoElement());
		await points();
		assert.deepEqual([asked, laid], [[], []]);
	}
});

test("a video that the page has thrown away is not kept", async () => {
	const { plays, points } = page();
	const [old, next] = [new HTMLVideoElement(), new HTMLVideoElement()];
	await plays(old);
	old.isConnected = false;
	await plays(next);
	// Whoever is still known is looked at when the pointer moves.
	let looked = 0;
	old.isConnected = true;
	old.checkVisibility = () => (looked += 1);
	next.checkVisibility = () => false;
	await points();
	assert.equal(looked, 0);
});

test("a bar that somebody has closed is not brought back by a late answer", async () => {
	let [now, first] = [0, undefined];
	const answers = [new Promise((next) => (first = next))];
	const { laid, plays, points, close } = page({ answers, clock: { now: () => now } });
	await plays(new HTMLVideoElement());
	now = 60_000;
	await points();
	assert.equal(laid.length, 1);
	close();
	first();
	await points();
	assert.equal(laid.length, 1);
});
