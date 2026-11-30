// Passkeys from the browser's side: whether this page can use them, and the two ceremonies.
// The burrow sends WebAuthn options as JSON (binary fields in base64url) and takes the
// credential back the same way; this file turns one into the other, as
// `PublicKeyCredential.parseCreationOptionsFromJSON` and `toJSON()` do where browsers have them.

import type { Clapier } from '#lib/api.ts';

export function b64url(buf: ArrayBuffer | Uint8Array): string {
	const bytes = buf instanceof Uint8Array ? buf : new Uint8Array(buf);
	let s = '';
	for (const b of bytes) s += String.fromCharCode(b);
	return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

export function unb64url(s: string): Uint8Array<ArrayBuffer> {
	const b = atob(s.replace(/-/g, '+').replace(/_/g, '/') + '==='.slice((s.length + 3) % 4));
	const out = new Uint8Array(b.length);
	for (let i = 0; i < b.length; i++) out[i] = b.charCodeAt(i);
	return out;
}

/**
 * Where passkeys work from this page: the burrow names an origin for them, and this page is
 * a secure context at exactly that origin, in a browser that has WebAuthn.
 */
export function passkeysHere(c: Clapier | undefined, origin = typeof location === 'undefined' ? '' : location.origin, secure = typeof isSecureContext !== 'undefined' && isSecureContext, webauthn = typeof PublicKeyCredential !== 'undefined'): boolean {
	return !!c?.passkeys && secure && webauthn && origin === c.passkeys;
}

/**
 * How someone gets in from this page: a passkey, a password, or (neither works here) by
 * opening clapier at its passkeys' origin. Never a dead option.
 */
export type Ways = { passkey: boolean; password: boolean; elsewhere: string | null };

export function ways(c: Clapier | undefined, here = passkeysHere(c)): Ways {
	const password = !!c?.passwords;
	return { passkey: here, password, elsewhere: !here && !password && c?.passkeys ? c.passkeys : null };
}

type Json = Record<string, unknown>;

/** The options the burrow sent, as `navigator.credentials.create` takes them. */
export function creationOptions(json: unknown): CredentialCreationOptions {
	const pk = (json as { publicKey: Json }).publicKey;
	const user = pk.user as Json;
	return {
		publicKey: {
			...(pk as unknown as PublicKeyCredentialCreationOptions),
			challenge: unb64url(pk.challenge as string),
			user: { ...(user as unknown as PublicKeyCredentialUserEntity), id: unb64url(user.id as string) },
			excludeCredentials: ((pk.excludeCredentials as Json[] | undefined) ?? []).map((c) => ({ ...(c as unknown as PublicKeyCredentialDescriptor), id: unb64url(c.id as string) }))
		}
	};
}

/** The options the burrow sent, as `navigator.credentials.get` takes them. */
export function requestOptions(json: unknown): CredentialRequestOptions {
	const pk = (json as { publicKey: Json }).publicKey;
	return {
		publicKey: {
			...(pk as unknown as PublicKeyCredentialRequestOptions),
			challenge: unb64url(pk.challenge as string),
			allowCredentials: ((pk.allowCredentials as Json[] | undefined) ?? []).map((c) => ({ ...(c as unknown as PublicKeyCredentialDescriptor), id: unb64url(c.id as string) }))
		}
	};
}

/** A new credential as the burrow takes it. */
export function created(cred: PublicKeyCredential): Json {
	const r = cred.response as AuthenticatorAttestationResponse;
	return {
		id: cred.id,
		rawId: b64url(cred.rawId),
		type: cred.type,
		extensions: cred.getClientExtensionResults?.() ?? {},
		response: { attestationObject: b64url(r.attestationObject), clientDataJSON: b64url(r.clientDataJSON), transports: r.getTransports?.() ?? [] }
	};
}

/** An assertion as the burrow takes it. */
export function asserted(cred: PublicKeyCredential): Json {
	const r = cred.response as AuthenticatorAssertionResponse;
	return {
		id: cred.id,
		rawId: b64url(cred.rawId),
		type: cred.type,
		extensions: cred.getClientExtensionResults?.() ?? {},
		response: {
			authenticatorData: b64url(r.authenticatorData),
			clientDataJSON: b64url(r.clientDataJSON),
			signature: b64url(r.signature),
			userHandle: r.userHandle ? b64url(r.userHandle) : null
		}
	};
}

/** The person closed the browser's prompt (or it timed out): not an error to shout about. */
export const cancelled = (e: unknown) => e instanceof DOMException && (e.name === 'NotAllowedError' || e.name === 'AbortError');

/** A name for a new passkey, from what the browser says it runs on: « iPhone », « Mac ». */
export function deviceName(ua = typeof navigator === 'undefined' ? '' : navigator.userAgent): string {
	if (/iPhone/.test(ua)) return 'iPhone';
	if (/iPad/.test(ua)) return 'iPad';
	if (/Android/.test(ua)) return 'Android';
	if (/Macintosh/.test(ua)) return 'Mac';
	if (/Windows/.test(ua)) return 'Windows';
	if (/Linux/.test(ua)) return 'Linux';
	return '';
}
