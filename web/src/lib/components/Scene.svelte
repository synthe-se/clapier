<script lang="ts" module>
	export type SceneName = 'ears' | 'colours' | 'sounds' | 'dance' | 'update' | 'household' | 'sleep' | 'weather' | 'voice' | 'pairing';
</script>

<script lang="ts">
	// The landing's pictures: the brand's rabbit (RabbitAvatar's shapes, in the mark's 48 units)
	// doing what the words beside it say, on the brand's violet, the same in both themes. One
	// drawing language: the same rabbit at the same scale, cream lines on violet, the burrow's
	// floor under its feet. Decoration only (the words carry the meaning); what moves, moves
	// slowly, and not at all for a reader who asked for less motion (app.css).
	interface Props {
		name: SceneName;
	}
	let { name }: Props = $props();

	const LIT = ['#f0b43c', '#5fc08a', '#f08a7e'];
	const OFF = ['#c9c5bb', '#c9c5bb', '#c9c5bb'];
	const FLOOR = 52;
	// the eight colours of the tile's picker, the last one "off"
	const SWATCHES = ['#7c5cff', '#2b7bff', '#2fd36b', '#ffd23f', '#ff8a1f', '#ff4fa3', '#ffffff', null];
	// on an arc around the rabbit, 34 units from its feet
	const fan = SWATCHES.map((c, i) => {
		const a = ((18 + i * 10) * Math.PI) / 180;
		return { c, x: 52 + 34 * Math.sin(a), y: FLOOR - 34 * Math.cos(a) };
	});

	interface Rabbit {
		cx: number;
		s?: number;
		l?: number;
		r?: number;
		leds?: string[] | null;
		asleep?: boolean;
		/** Classes for the parts that move. */
		lc?: string;
		rc?: string;
		bc?: string;
	}
</script>

{#snippet rabbit({ cx, s = 1, l = 0, r = 42, leds = LIT, asleep = false, lc = '', rc = '', bc = '' }: Rabbit)}
	<ellipse class="floor" cx={cx} cy={FLOOR + 0.6} rx={13 * s} ry={1.8 * s} />
	<g transform="translate({cx - 24 * s} {FLOOR - 44 * s}) scale({s})">
		<g class={bc}>
			<g class={lc} transform="rotate({l} 21 19.5)">
				<ellipse cx="21" cy="11.3" rx="3.3" ry="8.2" class="fur" />
				<ellipse cx="21" cy="12.1" rx="1.4" ry="5.4" class="inner" />
			</g>
			<g class={rc} transform="rotate({r} 27 19.5)">
				<ellipse cx="27" cy="11.3" rx="3.3" ry="8.2" class="fur" />
			</g>
			<path d="M13 44C13 27 17 19.5 24 19.5S35 27 35 44Z" class="fur" />
			{#if asleep}
				<path d="M18.4 29.4a2 1.3 0 0 0 3.8 0M25.8 29.4a2 1.3 0 0 0 3.8 0" class="eyes" />
			{:else}
				<path d="M18.2 29a2.2 2.2 0 0 1 4.2 0M25.6 29a2.2 2.2 0 0 1 4.2 0" class="eyes" />
			{/if}
			<ellipse cx="16.9" cy="32.2" rx="1.9" ry="1.1" class="blush" />
			<ellipse cx="31.1" cy="32.2" rx="1.9" ry="1.1" class="blush" />
			{#if leds}
				<circle cx="19.5" cy="38" r="1.5" fill={leds[0]} />
				<circle cx="24" cy="38.6" r="1.5" fill={leds[1]} />
				<circle cx="28.5" cy="38" r="1.5" fill={leds[2]} />
			{/if}
			{#if name === 'update' && s === 1}
				<!-- its nose, the light on top of its head, glowing while it takes the new firmware -->
				<circle cx="24" cy="21.2" r="3.4" class="glow" />
				<circle cx="24" cy="21.2" r="1.3" fill="#f0b43c" />
			{/if}
			{#if name === 'weather'}
				<!-- the weather in its belly: a sun -->
				<g transform="translate(24 37.6)">
					<circle r="2.4" fill="#f0b43c" />
					<path class="rays" d="M0-3.6v-1.5M0 3.6v1.5M-3.6 0h-1.5M3.6 0h1.5M-2.5-2.5l-1.1-1.1M2.5 2.5l1.1 1.1M-2.5 2.5l-1.1 1.1M2.5-2.5l1.1-1.1" />
				</g>
			{/if}
		</g>
	</g>
{/snippet}

<svg class="scene" viewBox="0 0 96 56" preserveAspectRatio="xMidYMax meet" aria-hidden="true" focusable="false">
	{#if name === 'ears'}
		<!-- one ear up, the other going where it was asked, shown before it moves -->
		<g transform="translate(20 8)">
			<ellipse cx="27" cy="11.3" rx="3.3" ry="8.2" class="ghost" transform="rotate(14 27 19.5)" />
			<path class="line" d="M45.4 14.6A19 19 0 0 0 35 2.3M36.3 4.5 35 2.3l2.6-.5" />
		</g>
		{@render rabbit({ cx: 44, l: 0, r: 80, rc: 'swing' })}
	{:else if name === 'colours'}
		{@render rabbit({ cx: 34, leds: ['#2fd36b', '#2fd36b', '#2fd36b'] })}
		<g transform="translate(10 8)">
			<circle cx="19.5" cy="38" r="3.2" class="halo" />
			<circle cx="24" cy="38.6" r="3.2" class="halo" />
			<circle cx="28.5" cy="38" r="3.2" class="halo" />
		</g>
		{#each fan as d, i (i)}
			{#if d.c}
				<circle cx={d.x} cy={d.y} r="2.5" fill={d.c} />
			{:else}
				<circle cx={d.x} cy={d.y} r="2.1" class="off" />
				<path class="off" d="M{d.x - 1.5} {d.y + 1.5}l3-3" />
			{/if}
		{/each}
		<circle cx={fan[2].x} cy={fan[2].y} r="4.2" class="ring" />
	{:else if name === 'sounds'}
		{@render rabbit({ cx: 34 })}
		<g class="waves">
			<path d="M50.5 30.5a5 5 0 0 1 0 7" />
			<path d="M54 27a10 10 0 0 1 0 14" />
			<path d="M57.5 23.5a15 15 0 0 1 0 21" />
		</g>
		<g class="notes">
			<g class="note n1" transform="translate(68 12)">
				<ellipse cx="0" cy="8" rx="2.4" ry="1.7" transform="rotate(-20 0 8)" />
				<path d="M2.2 7.6V0q2.6 1.2 3.4 3.6" />
			</g>
			<g class="note n2" transform="translate(80 22)">
				<ellipse cx="0" cy="8" rx="2.4" ry="1.7" transform="rotate(-20 0 8)" />
				<path d="M2.2 7.6V0q2.6 1.2 3.4 3.6" />
			</g>
		</g>
	{:else if name === 'dance'}
		<g class="moves">
			<path d="M28 24q-3.4 6 0 12M23 27q-2.4 4 0 8" />
			<path d="M68 24q3.4 6 0 12M73 27q2.4 4 0 8" />
		</g>
		{@render rabbit({ cx: 48, l: -32, r: 56, bc: 'sway', lc: 'flap-l', rc: 'flap-r' })}
	{:else if name === 'update'}
		<!-- the new firmware comes down the network to it, from where it sits -->
		<path class="dots fall" d="M48 0V10" />
		<path class="line" d="M45.6 8.2 48 10.6l2.4-2.4" />
		{@render rabbit({ cx: 48, l: -8, r: 8 })}
	{:else if name === 'household'}
		{@render rabbit({ cx: 30, l: 0, r: 42 })}
		{@render rabbit({ cx: 55, s: 0.78, l: -14, r: 14 })}
		{@render rabbit({ cx: 75, s: 0.58, l: -40, r: 0 })}
	{:else if name === 'sleep'}
		{@render rabbit({ cx: 40, l: -112, r: 112, leds: OFF, asleep: true })}
		<path class="moon" d="M72.6 9.4a6.4 6.4 0 1 0 6 9.2 5 5 0 0 1-6-9.2Z" />
		<text class="zz" x="80" y="10">z</text>
		<text class="zz small" x="85" y="5">z</text>
	{:else if name === 'weather'}
		{@render rabbit({ cx: 40, leds: null, l: -6, r: 30 })}
		<path class="cloud" d="M64 22h16a4 4 0 0 0 0-8 5.5 5.5 0 0 0-10.4-1.6A4.4 4.4 0 0 0 64 22Z" />
	{:else if name === 'voice'}
		{@render rabbit({ cx: 32, l: 0, r: 20 })}
		<!-- what it says: the time, read aloud -->
		<path class="line" d="M58 8h22a6 6 0 0 1 6 6v10a6 6 0 0 1-6 6H62l-6 5 1.4-5.4A6 6 0 0 1 52 24V14a6 6 0 0 1 6-6Z" />
		<circle cx="69" cy="19" r="6" class="line" />
		<path class="line" d="M69 15.4V19l2.6 1.6" />
	{:else if name === 'pairing'}
		{@render rabbit({ cx: 26, s: 0.82, l: -6, r: 40 })}
		{@render rabbit({ cx: 70, s: 0.82, l: -40, r: 6 })}
		<path class="dots link" d="M37.1 21.6Q48 8 58.9 21.6" />
	{/if}
</svg>

<style>
	.scene { display: block; width: 100%; height: 100%; overflow: visible; }
	.fur { fill: #f2f0ea; stroke: #7c6ad6; stroke-width: 0.8; }
	.inner { fill: #b3a4ff; }
	.eyes { fill: none; stroke: #4f37b0; stroke-width: 1.7; stroke-linecap: round; }
	.blush { fill: #e6a49a; opacity: 0.85; }
	/* the burrow's floor, under its feet */
	.floor { fill: #3b2789; }
	/* lines drawn around the rabbit: cream on the violet, one weight */
	.line, .waves, .moves, .notes path { fill: none; stroke: #f2f0ea; stroke-width: 1.3; stroke-linecap: round; stroke-linejoin: round; }
	.ghost { fill: none; stroke: #f2f0ea; stroke-width: 0.9; stroke-dasharray: 1.6 1.4; opacity: 0.75; }
	.dots { fill: none; stroke: #f2f0ea; stroke-width: 1.5; stroke-linecap: round; stroke-dasharray: 0 3; }
	.notes ellipse { fill: #f2f0ea; }
	.halo { fill: #2fd36b; opacity: 0.28; }
	.ring { fill: none; stroke: #f2f0ea; stroke-width: 0.9; }
	.off { fill: none; stroke: #f2f0ea; stroke-width: 0.9; opacity: 0.8; }
	.glow { fill: #f0b43c; opacity: 0.3; }
	.rays { stroke: #f0b43c; stroke-width: 0.8; stroke-linecap: round; }
	.moon { fill: #f0b43c; }
	.zz { fill: #f2f0ea; font: 500 7px var(--font-display); }
	.zz.small { font-size: 5px; opacity: 0.7; }
	.cloud { fill: #f2f0ea; opacity: 0.9; }

	/* slow motion, never for a reader who asked for less (app.css stops every animation) */
	.swing { transform-origin: 27px 19.5px; animation: swing 4.8s ease-in-out infinite; }
	@keyframes swing { 0%, 30% { transform: rotate(80deg); } 50%, 80% { transform: rotate(14deg); } }
	.sway { transform-origin: 24px 44px; animation: sway 2.4s ease-in-out infinite; }
	@keyframes sway { 0%, 100% { transform: rotate(-8deg); } 50% { transform: rotate(8deg); } }
	.flap-l { transform-origin: 21px 19.5px; animation: flap-l 1.2s ease-in-out infinite alternate; }
	@keyframes flap-l { from { transform: rotate(-32deg); } to { transform: rotate(-6deg); } }
	.flap-r { transform-origin: 27px 19.5px; animation: flap-r 1.2s ease-in-out infinite alternate; }
	@keyframes flap-r { from { transform: rotate(20deg); } to { transform: rotate(56deg); } }
	.waves path { animation: wave 2.4s ease-in-out infinite; }
	.waves path:nth-child(2) { animation-delay: 0.3s; }
	.waves path:nth-child(3) { animation-delay: 0.6s; }
	@keyframes wave { 50% { opacity: 0.3; } }
	.fall { animation: fall 1.6s linear infinite; }
	@keyframes fall { to { stroke-dashoffset: -6; } }
	.link { animation: link 2.4s linear infinite; }
	@keyframes link { to { stroke-dashoffset: -6; } }
</style>
