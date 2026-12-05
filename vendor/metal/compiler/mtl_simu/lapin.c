// lapin 0.2's natives in the simulator (opcodes 152 to 163).
// The contract is nabgcc's docs/lapin-natives.md; lapin.h says what is
// real here and what is a stand-in.
//
// The TLS stand-in. Each slot follows the contract's states (0 free,
// 1 handshaking, 2 open, 3 the server closed, -n we failed and sent the
// alert n, -(256+n) the server sent the alert n), its buffer rules
// (tlsGet gives at most 4 KB at once; tlsPut takes nothing while a
// record's data waits for tlsRecv; tlsSend answers 0 until open and after
// tlsClose; a slot is free again once closed or failed and its output
// given) and its errors (-1 no free slot, -2 no pin, -3 a name over 64
// bytes). The bytes on the wire are TLS's record layer in plaintext:
//
//   record   = type (1) | 0x03 0x03 | length (2, big-endian) | payload
//   type     0x16 handshake, 0x17 application data, 0x15 alert
//
//   client -> 0x16 [0x01, server name...]     tlsStart's "ClientHello"
//   server -> 0x16 [0x02, pin (32 bytes)]     the key it presents: the
//             connection opens if the pin is the current or the next one
//             the rabbit holds (the next one then becomes the current one),
//             else it fails with bad_certificate (-42)
//   either -> 0x17 [data]                     application data, as it is
//   either -> 0x15 [level, description]       an alert; close_notify is 0
//
// A test's server speaks this to the bytecode over the simulator's TCP.

#include <string.h>
#include "lapin.h"

// --- SHA-256 (FIPS 180-4) and HMAC (RFC 2104) ---------------------------

typedef struct { unsigned int h[8]; unsigned char buf[64]; int n; unsigned long long len; } sha_ctx;

static const unsigned int K256[64] = {
	0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,
	0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,
	0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,
	0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,
	0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,
	0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,
	0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,
	0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2};

#define ROR(x,n) (((x)>>(n))|((x)<<(32-(n))))

static void sha_block(sha_ctx* c, const unsigned char* p)
{
	unsigned int w[64], a, b, d, e, f, g, h, cc, t1, t2;
	int i;
	for (i = 0; i < 16; i++)
		w[i] = ((unsigned int)p[4*i] << 24) | ((unsigned int)p[4*i+1] << 16)
			| ((unsigned int)p[4*i+2] << 8) | p[4*i+3];
	for (i = 16; i < 64; i++)
	{
		unsigned int s0 = ROR(w[i-15],7) ^ ROR(w[i-15],18) ^ (w[i-15] >> 3);
		unsigned int s1 = ROR(w[i-2],17) ^ ROR(w[i-2],19) ^ (w[i-2] >> 10);
		w[i] = w[i-16] + s0 + w[i-7] + s1;
	}
	a = c->h[0]; b = c->h[1]; cc = c->h[2]; d = c->h[3];
	e = c->h[4]; f = c->h[5]; g = c->h[6]; h = c->h[7];
	for (i = 0; i < 64; i++)
	{
		t1 = h + (ROR(e,6) ^ ROR(e,11) ^ ROR(e,25)) + ((e & f) ^ (~e & g)) + K256[i] + w[i];
		t2 = (ROR(a,2) ^ ROR(a,13) ^ ROR(a,22)) + ((a & b) ^ (a & cc) ^ (b & cc));
		h = g; g = f; f = e; e = d + t1; d = cc; cc = b; b = a; a = t1 + t2;
	}
	c->h[0] += a; c->h[1] += b; c->h[2] += cc; c->h[3] += d;
	c->h[4] += e; c->h[5] += f; c->h[6] += g; c->h[7] += h;
}

static void sha_init(sha_ctx* c)
{
	static const unsigned int iv[8] = {0x6a09e667,0xbb67ae85,0x3c6ef372,0xa54ff53a,
		0x510e527f,0x9b05688c,0x1f83d9ab,0x5be0cd19};
	memcpy(c->h, iv, sizeof iv);
	c->n = 0;
	c->len = 0;
}

static void sha_update(sha_ctx* c, const unsigned char* p, int len)
{
	c->len += (unsigned long long)len;
	while (len > 0)
	{
		int k = 64 - c->n;
		if (k > len) k = len;
		memcpy(c->buf + c->n, p, k);
		c->n += k; p += k; len -= k;
		if (c->n == 64) { sha_block(c, c->buf); c->n = 0; }
	}
}

static void sha_final(sha_ctx* c, unsigned char out[32])
{
	unsigned long long bits = c->len * 8;
	unsigned char pad = 0x80, zero = 0, lenb[8];
	int i;
	sha_update(c, &pad, 1);
	while (c->n != 56) sha_update(c, &zero, 1);
	for (i = 0; i < 8; i++) lenb[i] = (unsigned char)(bits >> (56 - 8*i));
	sha_update(c, lenb, 8);
	for (i = 0; i < 8; i++)
	{
		out[4*i] = c->h[i] >> 24; out[4*i+1] = c->h[i] >> 16;
		out[4*i+2] = c->h[i] >> 8; out[4*i+3] = c->h[i];
	}
}

void lapinSha256(const unsigned char* msg, int len, unsigned char out[32])
{
	sha_ctx c;
	sha_init(&c);
	sha_update(&c, msg, len);
	sha_final(&c, out);
}

void lapinHmacSha256(const unsigned char* key, int klen,
	const unsigned char* msg, int mlen, unsigned char out[32])
{
	unsigned char k[64], pad[64], inner[32];
	sha_ctx c;
	int i;
	memset(k, 0, 64);
	if (klen > 64) lapinSha256(key, klen, k); else memcpy(k, key, klen);
	for (i = 0; i < 64; i++) pad[i] = k[i] ^ 0x36;
	sha_init(&c); sha_update(&c, pad, 64); sha_update(&c, msg, mlen); sha_final(&c, inner);
	for (i = 0; i < 64; i++) pad[i] = k[i] ^ 0x5c;
	sha_init(&c); sha_update(&c, pad, 64); sha_update(&c, inner, 32); sha_final(&c, out);
}

int lapinCteq(const unsigned char* a, int alen, const unsigned char* b, int blen)
{
	unsigned char d = 0;
	int i;
	if (alen != blen) return 0;
	for (i = 0; i < alen; i++) d |= a[i] ^ b[i];
	return d == 0;
}

// --- The keys (0xD00 on the rabbit; here, the simulator's memory) --------

static int keys_held;	// 0: nothing given
static unsigned char pin_cur[32], pin_next[32], prog_key[64];
static int has_next;

static int unhex(const char* s, int len, unsigned char* out)
{
	int i;
	for (i = 0; i < len; i++)
	{
		char ch = s[i];
		int v = (ch >= '0' && ch <= '9') ? ch - '0'
			: (ch >= 'a' && ch <= 'f') ? ch - 'a' + 10
			: (ch >= 'A' && ch <= 'F') ? ch - 'A' + 10 : -1;
		if (v < 0) return -1;
		if (i & 1) out[i/2] |= v; else out[i/2] = v << 4;
	}
	return 0;
}

int lapinKeysSet(const char* pin, int pinlen, const char* key, int keylen)
{
	unsigned char p[32], k[65];
	if (pinlen <= 0 && keylen <= 0)
	{
		keys_held = 0; has_next = 0;
		memset(pin_cur, 0, 32); memset(prog_key, 0, 64);
		return 0;
	}
	if (pinlen > 0 && (pinlen != 64 || unhex(pin, 64, p))) return -1;
	// No check that the key is a point of the curve: the simulator has no P-256.
	if (keylen > 0 && (keylen != 130 || unhex(key, 130, k) || k[0] != 4)) return -1;
	keys_held = 1; has_next = 0;
	if (pinlen > 0) memcpy(pin_cur, p, 32); else memset(pin_cur, 0, 32);
	if (keylen > 0) memcpy(prog_key, k + 1, 64); else memset(prog_key, 0, 64);
	return 0;
}

int lapinKeysRotate(const char* statement, int slen, const char* sig, int siglen)
{
	(void)statement; (void)slen; (void)sig; (void)siglen;
	return -1;	// no signature check here: refused, as an invalid one is
}

static int pin_held(void)
{
	static const unsigned char zero[32];
	return keys_held && memcmp(pin_cur, zero, 32) != 0;
}

// --- TLS, plaintext records ----------------------------------------------

#define NSLOT 2
#define REC_MAX (LAPIN_TLS_REC + 256)

typedef struct {
	int state;
	int closing;	// tlsClose called: free once the output is given
	unsigned char out[LAPIN_TLS_OUT + 5 + 64];
	int outlen;
	unsigned char in[5 + REC_MAX];	// the record being received
	int inlen;
	unsigned char data[LAPIN_TLS_REC];	// a record's data, for tlsRecv
	int datalen;	// -1: none
} tls_slot;

static tls_slot slots[NSLOT];

static void queue(tls_slot* t, int type, const unsigned char* p, int len)
{
	unsigned char* q = t->out + t->outlen;
	q[0] = type; q[1] = 3; q[2] = 3; q[3] = len >> 8; q[4] = len;
	memcpy(q + 5, p, len);
	t->outlen += 5 + len;
}

static int fail(tls_slot* t, int alert)
{
	unsigned char a[2] = {2, (unsigned char)alert};
	t->outlen = 0;
	queue(t, 0x15, a, 2);
	t->state = -alert;
	return t->state;
}

static int bad_slot(int slot) { return slot < 0 || slot >= NSLOT; }

int lapinTlsStart(const char* server, int len)
{
	int i;
	unsigned char hello[1 + 64];
	if (!pin_held()) return -2;
	if (len > 64) return -3;
	for (i = 0; i < NSLOT; i++) if (slots[i].state == 0 && slots[i].outlen == 0) break;
	if (i == NSLOT) return -1;
	memset(&slots[i], 0, sizeof slots[i]);
	slots[i].state = 1;
	slots[i].datalen = -1;
	hello[0] = 1;
	if (len > 0) memcpy(hello + 1, server, len);
	queue(&slots[i], 0x16, hello, 1 + len);
	return i;
}

static int handle(tls_slot* t, int type, const unsigned char* p, int len)
{
	if (type == 0x15)
	{
		if (len != 2) return fail(t, 50);
		if (p[1] == 0) { if (t->state == 2) t->state = 3; return 0; }
		if (p[1] == 90) return 0;	// user_canceled: ignored
		t->state = -(256 + p[1]);
		t->outlen = 0;
		return t->state;
	}
	if (type == 0x16)
	{
		if (t->state != 1 || len != 33 || p[0] != 2) return fail(t, 10);
		if (memcmp(p + 1, pin_cur, 32) == 0) { t->state = 2; return 0; }
		if (has_next && memcmp(p + 1, pin_next, 32) == 0)
		{
			memcpy(pin_cur, pin_next, 32);
			has_next = 0;
			t->state = 2;
			return 0;
		}
		return fail(t, 42);
	}
	if (type == 0x17)
	{
		if (t->state != 2) return fail(t, 10);
		if (len > LAPIN_TLS_REC) return fail(t, 22);
		memcpy(t->data, p, len);
		t->datalen = len;
		return 0;
	}
	return fail(t, 10);
}

int lapinTlsPut(int slot, const unsigned char* buf, int len)
{
	tls_slot* t;
	int taken = 0;
	if (bad_slot(slot)) return -1;
	t = &slots[slot];
	if (t->state < 0) return t->state;
	if (t->state == 0 || t->closing) return 0;
	while (taken < len && t->datalen < 0)
	{
		int need = 5, k, rlen;
		if (t->inlen >= 5)
		{
			rlen = (t->in[3] << 8) | t->in[4];
			if (rlen > REC_MAX) return fail(t, 22);
			need = 5 + rlen;
		}
		k = need - t->inlen;
		if (k > len - taken) k = len - taken;
		memcpy(t->in + t->inlen, buf + taken, k);
		t->inlen += k;
		taken += k;
		if (t->inlen >= 5 && t->inlen == 5 + ((t->in[3] << 8) | t->in[4]))
		{
			int r = handle(t, t->in[0], t->in + 5, t->inlen - 5);
			t->inlen = 0;
			if (r < 0) return r;
		}
	}
	return taken;
}

int lapinTlsGet(int slot, unsigned char* out, int cap)
{
	tls_slot* t;
	int n;
	if (bad_slot(slot)) return -1;
	t = &slots[slot];
	if (t->outlen == 0) return -1;
	n = t->outlen > cap ? cap : t->outlen;
	memcpy(out, t->out, n);
	memmove(t->out, t->out + n, t->outlen - n);
	t->outlen -= n;
	if (t->outlen == 0 && (t->closing || t->state < 0)) t->state = 0;
	return n;
}

int lapinTlsSend(int slot, const unsigned char* buf, int len)
{
	tls_slot* t;
	int room;
	if (bad_slot(slot)) return -1;
	t = &slots[slot];
	if (t->state < 0) return t->state;
	if ((t->state != 2 && t->state != 3) || t->closing) return 0;
	room = LAPIN_TLS_OUT - t->outlen - 5;
	if (room <= 0 || len <= 0) return 0;
	if (len > room) len = room;
	queue(t, 0x17, buf, len);
	return len;
}

int lapinTlsRecv(int slot, unsigned char* out, int cap)
{
	tls_slot* t;
	int n;
	if (bad_slot(slot)) return -1;
	t = &slots[slot];
	if (t->datalen < 0) return -1;
	n = t->datalen > cap ? cap : t->datalen;
	memcpy(out, t->data, n);
	t->datalen = -1;
	return n;
}

int lapinTlsState(int slot)
{
	if (bad_slot(slot)) return -1;
	return slots[slot].state;
}

int lapinTlsClose(int slot)
{
	tls_slot* t;
	if (bad_slot(slot)) return -1;
	t = &slots[slot];
	if (t->state == 2 || t->state == 3)
	{
		unsigned char a[2] = {1, 0};
		if (!t->closing) queue(t, 0x15, a, 2);
		t->closing = 1;
	}
	else
	{
		t->outlen = 0;
		t->state = 0;
		t->closing = 0;
	}
	t->datalen = -1;
	t->inlen = 0;
	return 0;
}
