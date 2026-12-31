# 79. Key the derived digest, not the pre-image

**Lesson:** Before adding a key, salt, or per-run transform to an
identity a cache materializes, ask *what does the cache actually store?*
If it stores the derived digest, layer the new transform **outside** that
digest so replay reconstructs the output from cached state, and keep the
transform out of the cache's invalidation fingerprint — it is a
finalization concern, not a walk concern. Keying the pre-image silently
couples the cache key to the secret and forces either a re-walk on every
key change or spilling the pre-image to disk (cf. lesson 56).

**Opt-in keyed author hashing had to harden published output without
breaking the #334 cache-replay invariant** (#956, `4493598a`).
`--emit-author-details` emits a SHA-256 of the canonical email, and the
persistent VCS cache stores only that digest — never the plaintext (a
`from_digest` identity *is* the digest). The obvious construction,
`HMAC(key, email)`, cannot be reproduced from a cached walk: the email is
gone, so replay would emit a different value and violate the
bit-identical-replay contract. The shipped construction keys the *inner*
digest — `HMAC-SHA256(key, hex(SHA-256(email)))` — applied at
finalization over the exact value the cache retained. A cached walk
re-finalizes under any key with no re-walk, and
`keyed_emit_survives_a_cache_round_trip` pins it. Security is unchanged:
the attacker must hold the key to compute the outer HMAC for any
candidate, so the public inner digest does not weaken it.
