<script lang="ts">
	/**
	 * "On this page": the headings of the content beside it, as a list that
	 * follows the reader down the page.
	 *
	 * The list is read from the rendered document rather than from data, because
	 * the two pages that use it get their headings from different places — a
	 * report's sections are in its template, a guide's come out of Markdown — and
	 * both end up as `<h2>`/`<h3>` elements in the same container. Scanning the
	 * DOM is the one rule that cannot disagree with what is on screen; a list kept
	 * by hand would drift the first time somebody added a section.
	 *
	 * Ids are assigned here for the same reason: nothing upstream writes them (the
	 * Markdown renderer emits a bare `<h2>`), and the id only has to exist by the
	 * time something scrolls to it.
	 *
	 * The rail sits in the gutter to the left of the content, so it is shown only
	 * where there is a gutter wide enough to hold it — the page keeps its column
	 * width, and below ~1600px the list is simply not there rather than squeezed
	 * into the layout.
	 */
	import { onMount } from 'svelte';
	import type { Snippet } from 'svelte';

	type Item = { id: string; text: string; children: Item[] };

	let {
		/** Which headings make the list: `h2` for a page of sections, `h2, h3` for an article. */
		levels = 'h2, h3',
		label = 'On this page',
		children
	}: { levels?: string; label?: string; children: Snippet } = $props();

	/**
	 * Where the list starts and where a scrolled-to heading stops: below the
	 * sticky site header, plus a line of air. Measured rather than guessed — the
	 * header is a different height on a phone than on the screen this rail needs.
	 */
	let offset = $state(112);

	let content = $state<HTMLElement>();
	let items = $state<Item[]>([]);
	let activeId = $state('');
	/** The same order as the rendered list, for the scroll spy to walk. */
	let targets: { id: string; el: HTMLElement }[] = [];

	/** "Weapons & support" -> "weapons-support". */
	function slug(text: string): string {
		return (
			text
				.toLowerCase()
				.replace(/[^a-z0-9]+/g, '-')
				.replace(/^-+|-+$/g, '') || 'section'
		);
	}

	/** Where the sticky header ends, which is where the list and scroll targets start. */
	function measure() {
		const header =
			document.querySelector<HTMLElement>('header.sticky') ?? document.querySelector('header');
		offset = Math.round(header?.getBoundingClientRect().height ?? 96) + 16;
	}

	/**
	 * Walk the content once, name every heading, and fold the flat run into a
	 * two-level list: the shallowest headings present are the top level, anything
	 * deeper hangs off the one before it. A heading that arrives before any
	 * shallower one starts the list rather than being dropped.
	 */
	function scan() {
		if (!content) return;
		measure();

		const elements = [...content.querySelectorAll<HTMLElement>(levels)].filter((element) =>
			(element.textContent ?? '').trim()
		);
		const used = new Set(elements.map((element) => element.id).filter(Boolean));

		const flat: { id: string; text: string; level: number }[] = [];
		for (const element of elements) {
			const text = (element.textContent ?? '').trim().replace(/\s+/g, ' ');
			let id = element.id;
			if (!id) {
				const base = slug(text);
				id = base;
				for (let n = 2; used.has(id); n += 1) id = `${base}-${n}`;
				element.id = id;
			}
			used.add(id);
			// Clearing the sticky header has to be the target's job: an offset on
			// the scroll call would be undone by the next anchor navigation.
			element.style.scrollMarginTop = `${offset}px`;
			flat.push({ id, text, level: Number(element.tagName.slice(1)) });
		}

		const shallowest = flat.reduce((min, heading) => Math.min(min, heading.level), Infinity);
		const tree: Item[] = [];
		let top: Item | null = null;
		for (const heading of flat) {
			if (heading.level <= shallowest || !top) {
				top = { id: heading.id, text: heading.text, children: [] };
				tree.push(top);
			} else {
				top.children.push({ id: heading.id, text: heading.text, children: [] });
			}
		}

		items = tree;
		targets = elements.map((element) => ({ id: element.id, el: element }));
		spy();
	}

	/**
	 * The current section is the last heading that has passed under the header —
	 * which is what a reader would say, and unlike an intersection ratio it does
	 * not jump about when two headings share the screen. At the very bottom of the
	 * page the last heading wins, so the list cannot end up pointing at a section
	 * that is already behind the reader.
	 */
	function spy() {
		if (targets.length === 0) return;
		let current = targets[0].id;
		for (const target of targets) {
			// A few pixels of slack: a heading scrolled to the line by this very
			// component lands a fraction *below* it, and without the slack the
			// section that was clicked is the one section not marked current.
			if (target.el.getBoundingClientRect().top > offset + 8) break;
			current = target.id;
		}
		const bottom = window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 2;
		activeId = bottom ? targets[targets.length - 1].id : current;
	}

	function go(event: MouseEvent, id: string) {
		const element = document.getElementById(id);
		if (!element) return;
		event.preventDefault();
		// The hash is the point of a link, so keep it even though the scroll is
		// ours: a copy of the address bar still names the section.
		history.replaceState(history.state, '', `#${id}`);
		element.scrollIntoView({
			// Smooth scrolling is motion; anyone who asked for less gets the jump.
			behavior: window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth',
			block: 'start'
		});
		activeId = id;
	}

	let frame = 0;
	/** A resize can change the header's height and every heading's position. */
	function remeasure() {
		measure();
		for (const target of targets) target.el.style.scrollMarginTop = `${offset}px`;
		onScroll();
	}

	function onScroll() {
		if (frame) return;
		frame = requestAnimationFrame(() => {
			frame = 0;
			spy();
		});
	}

	onMount(() => {
		window.addEventListener('scroll', onScroll, { passive: true });
		window.addEventListener('resize', remeasure);
		return () => {
			window.removeEventListener('scroll', onScroll);
			window.removeEventListener('resize', remeasure);
			if (frame) cancelAnimationFrame(frame);
		};
	});

	// The content can change under us — the report's support sections are dropped
	// when a night predates device recording — so the list re-reads the document
	// rather than assuming the first pass was the last. Reading `content` and
	// `levels` inside `scan` is what subscribes this to them.
	$effect(() => {
		if (typeof window !== 'undefined') scan();
	});
</script>

<div class="relative">
	<aside class="absolute top-0 bottom-0 -left-52 hidden w-44 min-[1600px]:block">
		{#if items.length > 1}
			<nav
				aria-label={label}
				class="sticky overflow-y-auto overscroll-contain"
				style="top: {offset}px; max-height: calc(100vh - {offset + 32}px)"
			>
				<p class="label text-faint">{label}</p>
				<ul class="mt-3 flex flex-col">
					{#each items as item (item.id)}
						<li>
							<a
								href="#{item.id}"
								onclick={(event) => go(event, item.id)}
								aria-current={activeId === item.id ? 'true' : undefined}
								class="-ml-px block border-l-2 py-1 pl-3 text-sm leading-snug transition-colors {activeId ===
								item.id
									? 'border-ember text-ink'
									: 'border-transparent text-faint hover:border-line-hi hover:text-dim'}"
							>
								{item.text}
							</a>
							{#each item.children as child (child.id)}
								<a
									href="#{child.id}"
									onclick={(event) => go(event, child.id)}
									aria-current={activeId === child.id ? 'true' : undefined}
									class="-ml-px block border-l-2 py-1 pl-6 text-[0.8125rem] leading-snug transition-colors {activeId ===
									child.id
										? 'border-ember text-ink'
										: 'border-transparent text-faint hover:border-line-hi hover:text-dim'}"
								>
									{child.text}
								</a>
							{/each}
						</li>
					{/each}
				</ul>
			</nav>
		{/if}
	</aside>

	<div bind:this={content}>
		{@render children()}
	</div>
</div>
