// A refusal in the person's words: the burrow sends a code, never a sentence.

import { m } from '#lib/paraglide/messages.js';
import { ApiError } from '#lib/api.ts';

const WORDS: Record<string, () => string> = {
	unreachable: m.error_unreachable,
	bad_ip: m.error_bad_ip,
	bad_mac: m.error_bad_mac,
	unknown_rabbit: m.error_unknown_rabbit,
	no_reply: m.error_no_reply,
	cmd_empty: m.error_cmd_empty,
	cmd_not_allowed: m.error_cmd_not_allowed,
	vol_floor: m.error_vol_floor,
	vol_number: m.error_vol_number,
	ears_range: m.error_ears_range,
	no_overlay: m.error_no_overlay,
	install_failed: m.error_install_failed,
	name_length: m.error_name_length,
	name_chars: m.error_name_chars,
	name_failed: m.error_name_failed,
	fw_shape: m.error_fw_shape,
	fw_size: m.error_fw_size,
	fw_vectors: m.error_fw_vectors,
	fw_name: m.error_file_name,
	fw_missing: m.error_fw_missing,
	fw_keep_failed: m.error_fw_keep_failed,
	sound_shape: m.error_sound_shape,
	sound_name: m.error_file_name,
	sound_size: m.error_sound_size,
	sound_keep_failed: m.error_sound_keep_failed,
	ears_failed: m.error_ears_failed,
	no_lapin: m.error_no_lapin,
	signed_out: m.error_signed_out,
	csrf: m.error_csrf,
	cross_site: m.error_cross_site,
	unknown_household: m.error_unknown_household,
	owners_only: m.error_owners_only,
	admins_only: m.error_admins_only,
	last_owner: m.error_last_owner,
	household_has_members: m.error_household_has_members,
	invitation_unknown: m.error_invitation_unknown,
	invitation_needed: m.error_invitation_needed,
	login_length: m.error_login_length,
	login_chars: m.error_name_chars,
	login_taken: m.error_login_taken,
	password_short: m.error_password_short,
	password_long: m.error_password_long,
	password_wrong: m.error_password_wrong,
	signin_wrong: m.error_signin_wrong,
	code_wrong: m.error_code_wrong,
	passwords_off: m.error_passwords_off,
	passkeys_off: m.error_passkeys_off,
	passkey_refused: m.error_passkey_refused,
	passkey_unknown: m.error_passkey_unknown,
	passkey_taken: m.error_passkey_taken,
	ceremony_unknown: m.error_ceremony_unknown,
	last_way_in: m.error_last_way_in,
	email_shape: m.error_email_shape,
	email_needed: m.error_email_needed,
	no_mail: m.error_no_mail,
	link_unknown: m.error_link_unknown,
	setup_code: m.error_setup_code,
	setup_far: m.error_setup_far,
	already_set_up: m.error_already_set_up,
	claim_taken: m.error_claim_taken,
	claim_busy: m.error_claim_busy,
	claim_gone: m.error_claim_gone,
	claim_wrong: m.error_claim_wrong,
	button_unheard: m.error_button_unheard,
	claim_by_token: m.error_claim_by_token,
	claim_contested: m.error_claim_contested,
	claim_field_long: m.error_claim_field_long,
	claims_full: m.error_claims_full,
	rabbit_away: m.error_rabbit_away,
	file_missing: m.error_file_missing,
	household_name_length: m.error_household_name_length,
	confirm_login: m.error_confirm_login,
	email_unverified: m.error_email_unverified,
	email_taken: m.error_email_taken,
	conflict: m.error_conflict
};

export function errorText(error: unknown): string {
	if (error instanceof ApiError) {
		if (error.code === 'chor_rejected') return m.error_chor_rejected({ reason: error.detail ?? '' });
		// a limit: how long to wait, in minutes
		if (error.code === 'too_many') return m.error_too_many({ minutes: Math.max(1, Math.ceil(Number(error.detail ?? 60) / 60)) });
		if (error.code === 'quota') return m.error_quota({ megabytes: Math.round(Number(error.detail ?? 0) / 1048576) });
		const words = WORDS[error.code];
		if (words) return words();
	}
	return m.error_unknown();
}
