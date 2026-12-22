// The phone's side of Noise_NNpsk0_25519_ChaChaPoly_SHA256 (https://noiseprotocol.org).
// The primitives come from the audited noble libraries. The computer uses the Rust `snow`
// library, and scripts/check-link.mjs tests the two against each other.
import { chacha20poly1305 } from "@noble/ciphers/chacha.js";
import { x25519 } from "@noble/curves/ed25519.js";
import { hkdf } from "@noble/hashes/hkdf.js";
import { sha256 } from "@noble/hashes/sha2.js";

const NAME = "Noise_NNpsk0_25519_ChaChaPoly_SHA256";
const PROLOGUE = "nexus-phone/1";
type Bytes = Uint8Array<ArrayBuffer>;
const EMPTY = new Uint8Array(0);
const bytes = (text: string) => new Uint8Array(new TextEncoder().encode(text));

function concat(a: Bytes, b: Bytes): Bytes {
  const out = new Uint8Array(a.length + b.length);
  out.set(a);
  out.set(b, a.length);
  return out;
}

class Cipher {
  private count = 0;
  private key: Bytes;
  constructor(key: Bytes) {
    this.key = key;
  }
  private nonce(): Bytes {
    const nonce = new Uint8Array(12);
    new DataView(nonce.buffer).setBigUint64(4, BigInt(this.count++), true);
    return nonce;
  }
  seal(plain: Bytes, ad = EMPTY): Bytes {
    return chacha20poly1305(this.key, this.nonce(), ad).encrypt(plain);
  }
  open(sealed: Bytes, ad = EMPTY): Bytes {
    return chacha20poly1305(this.key, this.nonce(), ad).decrypt(sealed);
  }
}

export type Session = { send: Cipher; receive: Cipher };

export class Handshake {
  private chain: Bytes = sha256(bytes(NAME));
  private hash: Bytes = this.chain;
  private cipher!: Cipher;
  private secret: Bytes;
  private psk: Bytes;

  constructor(psk: Bytes, random: () => Bytes) {
    if (psk.length !== 32) throw new Error("bad secret");
    this.psk = psk;
    this.secret = random();
    this.mixHash(bytes(PROLOGUE));
  }

  private mixHash(data: Bytes) {
    this.hash = sha256(concat(this.hash, data));
  }
  private expand(input: Bytes, count: number): Bytes[] {
    const out = hkdf(sha256, input, this.chain, EMPTY, 32 * count);
    return Array.from({ length: count }, (_, i) => out.slice(i * 32, (i + 1) * 32));
  }
  private mixKey(input: Bytes) {
    const [chain, key] = this.expand(input, 2);
    this.chain = chain;
    this.cipher = new Cipher(key);
  }

  /** -> psk, e */
  first(): Bytes {
    const [chain, hash] = this.expand(this.psk, 3);
    this.chain = chain;
    this.mixHash(hash);
    const mine = x25519.getPublicKey(this.secret);
    this.mixHash(mine);
    this.mixKey(mine);
    const tag = this.cipher.seal(EMPTY, this.hash);
    this.mixHash(tag);
    return concat(mine, tag);
  }

  /** <- e, ee. Throws unless the computer knows the same secret. */
  finish(reply: Bytes): Session {
    if (reply.length !== 48) throw new Error("bad reply");
    const theirs = reply.slice(0, 32);
    this.mixHash(theirs);
    this.mixKey(theirs);
    this.mixKey(x25519.getSharedSecret(this.secret, theirs));
    this.cipher.open(reply.slice(32), this.hash);
    const [send, receive] = this.expand(EMPTY, 2);
    return { send: new Cipher(send), receive: new Cipher(receive) };
  }
}
