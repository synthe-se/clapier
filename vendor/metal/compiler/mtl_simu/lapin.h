// lapin 0.2's natives in the simulator (opcodes 152 to 163).
//
// The contract is nabgcc's docs/lapin-natives.md. Here:
// - hmacSha256, sha256 and cteq are real (FIPS 180-4, RFC 2104);
// - the TLS natives keep the contract's slots, states, buffer rules and
//   errors, but carry plaintext records (see lapin.c): no cryptography;
// - keysSet stores what it is given (any bytecode may call it: the
//   simulator has no setup page), keysRotate refuses everything (-1).

#ifndef LAPIN_H_
#define LAPIN_H_

void lapinSha256(const unsigned char* msg, int len, unsigned char out[32]);
void lapinHmacSha256(const unsigned char* key, int klen,
	const unsigned char* msg, int mlen, unsigned char out[32]);
int lapinCteq(const unsigned char* a, int alen, const unsigned char* b, int blen);

int lapinTlsStart(const char* server, int len);
int lapinTlsPut(int slot, const unsigned char* buf, int len);
// tlsGet and tlsRecv: the bytes waiting, copied into *out (at most cap);
// the count, or -1 for none (nil).
int lapinTlsGet(int slot, unsigned char* out, int cap);
int lapinTlsSend(int slot, const unsigned char* buf, int len);
int lapinTlsRecv(int slot, unsigned char* out, int cap);
int lapinTlsState(int slot);
int lapinTlsClose(int slot);

int lapinKeysSet(const char* pin, int pinlen, const char* key, int keylen);
int lapinKeysRotate(const char* statement, int slen, const char* sig, int siglen);

#define LAPIN_TLS_OUT 4096
#define LAPIN_TLS_REC 16384

#endif
