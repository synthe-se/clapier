// Where the landing shows (what clapier is, for someone who does not know yet): at /about for
// anyone, and at / for a visitor not signed in to a hosted clapier past its first account. A
// home clapier, and a hosted one waiting for its first account, keep their door at /.

import { route } from '#lib/route.svelte.ts';
import { who } from '#lib/session.svelte.ts';

export const onLanding = (): boolean =>
	route.page === 'about' || (route.page === 'burrow' && who.state === 'signed_out' && !!who.clapier?.hosted);

/** The landing's own way in is on screen: the header does not say it twice. */
export const landing = $state({ heroInView: true });
