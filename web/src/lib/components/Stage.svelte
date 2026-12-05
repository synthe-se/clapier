<script lang="ts">
	// The brand mark, large: the rabbit at the door of its burrow, on the floor of a violet band
	// (the landing's promise, the way in). 72 × 44 of the mark's units, the rabbit's 48 in the
	// middle, its last 4 below the floor (the band's edge), so it stands at its door as in the
	// mark. It fills the width it is given; the burrow's rings breathe. Decoration only.
	import RabbitAvatar from './RabbitAvatar.svelte';

	interface Props {
		/** Where its ears are (0..16 around the turn, 0 up). */
		ears: [number, number];
	}
	let { ears }: Props = $props();
</script>

<div class="stage" aria-hidden="true">
	<svg class="burrow" viewBox="-12 0 72 44" focusable="false">
		<path class="ring r3" d="M-11 44V36a35 35 0 0 1 70 0v8" />
		<path class="ring r2" d="M-5 44V36a29 29 0 0 1 58 0v8" />
		<path class="ring r1" d="M1 44V36a23 23 0 0 1 46 0v8" />
		<path class="door" d="M7 44V36a17 17 0 0 1 34 0v8Z" />
	</svg>
	<div class="rabbit">
		<RabbitAvatar {ears} awake size={240} />
	</div>
</div>

<style>
	.stage { position: relative; width: 100%; aspect-ratio: 72 / 44; overflow: hidden; }
	.burrow { position: absolute; inset: 0; width: 100%; height: 100%; }
	.door { fill: #3b2789; }
	.ring { fill: none; stroke: var(--raw-cloud); stroke-width: 1px; vector-effect: non-scaling-stroke; opacity: 0.14; }
	.r2 { opacity: 0.1; }
	.r3 { opacity: 0.06; }
	/* the burrow's rings breathe outwards, as its lights do */
	.ring { animation: ring 4.8s ease-in-out infinite; }
	.r2 { animation-delay: 0.5s; }
	.r3 { animation-delay: 1s; }
	@keyframes ring { 40% { opacity: 0.3; } }
	.rabbit { position: absolute; top: 0; left: calc(100% / 6); width: calc(200% / 3); }
	.rabbit :global(svg) { width: 100%; height: auto; }
	.rabbit :global(.ear) { transition-duration: 0.9s; }
</style>
