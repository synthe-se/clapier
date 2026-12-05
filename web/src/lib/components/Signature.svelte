<script lang="ts">
	// The signature of Synthèse, the studio that makes clapier: its mark (the S as one period of
	// a sine, two fainter partials humming under it, from synthe.se's brand) drawn in clapier's
	// ink so it reads on both grounds, and the words in the text face. One link, to synthe.se.
	import { m } from '#lib/paraglide/messages.js';
</script>

<a class="signature" href="https://synthe.se" rel="author external">
	<svg class="mark" viewBox="34 22 60 84" width="14" height="20" fill="none" aria-hidden="true" focusable="false">
		<g transform="translate(64 64) scale(0.78) translate(-64 -64)">
			<path class="partial" d="M64 18 L61.9 19.4 L59.8 20.9 L57.9 22.3 L56.2 23.8 L54.9 25.2 L53.8 26.6 L53.2 28.1 L53 29.5 L53.2 30.9 L53.8 32.4 L54.9 33.8 L56.2 35.2 L57.9 36.7 L59.8 38.1 L61.9 39.6 L64 41 L66.1 42.4 L68.2 43.9 L70.1 45.3 L71.8 46.8 L73.1 48.2 L74.2 49.6 L74.8 51.1 L75 52.5 L74.8 53.9 L74.2 55.4 L73.1 56.8 L71.8 58.2 L70.1 59.7 L68.2 61.1 L66.1 62.6 L64 64 L61.9 65.4 L59.8 66.9 L57.9 68.3 L56.2 69.8 L54.9 71.2 L53.8 72.6 L53.2 74.1 L53 75.5 L53.2 76.9 L53.8 78.4 L54.9 79.8 L56.2 81.2 L57.9 82.7 L59.8 84.1 L61.9 85.6 L64 87 L66.1 88.4 L68.2 89.9 L70.1 91.3 L71.8 92.8 L73.1 94.2 L74.2 95.6 L74.8 97.1 L75 98.5 L74.8 99.9 L74.2 101.4 L73.1 102.8 L71.8 104.2 L70.1 105.7 L68.2 107.1 L66.1 108.6 L64 110" stroke-width="3.5" />
			<path class="partial" d="M64 18 L62.3 19.4 L60.7 20.9 L59.4 22.3 L58.5 23.8 L58 25.2 L58.1 26.6 L58.7 28.1 L59.8 29.5 L61.2 30.9 L62.8 32.4 L64.6 33.8 L66.3 35.2 L67.8 36.7 L69 38.1 L69.7 39.6 L70 41 L69.7 42.4 L69 43.9 L67.8 45.3 L66.3 46.8 L64.6 48.2 L62.8 49.6 L61.2 51.1 L59.8 52.5 L58.7 53.9 L58.1 55.4 L58 56.8 L58.5 58.2 L59.4 59.7 L60.7 61.1 L62.3 62.6 L64 64 L65.7 65.4 L67.3 66.9 L68.6 68.3 L69.5 69.8 L70 71.2 L69.9 72.6 L69.3 74.1 L68.2 75.5 L66.8 76.9 L65.2 78.4 L63.4 79.8 L61.7 81.2 L60.2 82.7 L59 84.1 L58.3 85.6 L58 87 L58.3 88.4 L59 89.9 L60.2 91.3 L61.7 92.8 L63.4 94.2 L65.2 95.6 L66.8 97.1 L68.2 98.5 L69.3 99.9 L69.9 101.4 L70 102.8 L69.5 104.2 L68.6 105.7 L67.3 107.1 L65.7 108.6 L64 110" stroke-width="2.5" />
			<path class="fundamental" d="M81.4 18 L78.3 19.4 L75 20.9 L71.6 22.3 L68 23.8 L64.4 25.2 L60.8 26.6 L57.2 28.1 L53.7 29.5 L50.4 30.9 L47.2 32.4 L44.3 33.8 L41.7 35.2 L39.3 36.7 L37.3 38.1 L35.6 39.6 L34.4 41 L33.5 42.4 L33.1 43.9 L33 45.3 L33.4 46.8 L34.3 48.2 L35.5 49.6 L37.1 51.1 L39.1 52.5 L41.4 53.9 L44 55.4 L46.9 56.8 L50 58.2 L53.4 59.7 L56.8 61.1 L60.4 62.6 L64 64 L67.6 65.4 L71.2 66.9 L74.6 68.3 L78 69.8 L81.1 71.2 L84 72.6 L86.6 74.1 L88.9 75.5 L90.9 76.9 L92.5 78.4 L93.7 79.8 L94.6 81.2 L95 82.7 L94.9 84.1 L94.5 85.6 L93.6 87 L92.4 88.4 L90.7 89.9 L88.7 91.3 L86.3 92.7 L83.7 94.2 L80.8 95.6 L77.6 97.1 L74.3 98.5 L70.8 99.9 L67.2 101.4 L63.6 102.8 L60 104.2 L56.4 105.7 L53 107.1 L49.7 108.6 L46.6 110" stroke-width="13.5" stroke-linecap="round" />
		</g>
	</svg>
	<span>{m.landing_made_by()}</span>
</a>

<style>
	.signature { display: inline-flex; align-items: center; gap: var(--s-2); min-height: var(--control-h-xs); color: var(--ink-muted); font: var(--t-secondary); text-decoration: none; }
	.signature:hover span { text-decoration: underline; text-underline-offset: 2px; }
	.mark { flex: none; stroke: currentColor; }
	.partial { opacity: 0.45; }
</style>
