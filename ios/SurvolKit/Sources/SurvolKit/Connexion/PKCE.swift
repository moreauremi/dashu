// PKCE (RFC 7636), méthode S256, et la demande de connexion (§ 2.1 de ios/ARCHITECTURE.md).
// Choix pour SHA-256 : écrit ici en Swift pur (une trentaine de lignes, vérifié par les vecteurs du NIST et celui de la
// RFC 7636) plutôt que CryptoKit injecté : le paquet reste sans dépendance et se teste tel quel sous Linux.

import Foundation

public struct PKCE: Sendable, Equatable {
    public let verificateur: String
    public let defi: String

    /// 32 octets au hasard du système, en base64 URL : 43 caractères, comme l'exige la RFC (43 à 128).
    public init() {
        self.init(verificateur: Self.aleatoire(octets: 32))
    }

    public init(verificateur: String) {
        self.verificateur = verificateur
        self.defi = Self.base64URL(SHA256.empreinte(Data(verificateur.utf8)))
    }

    /// Octets aléatoires (`SystemRandomNumberGenerator`, sûr pour la cryptographie) en base64 URL sans remplissage.
    public static func aleatoire(octets: Int) -> String {
        var g = SystemRandomNumberGenerator()
        return base64URL(Data((0..<octets).map { _ in UInt8.random(in: 0...255, using: &g) }))
    }

    static func base64URL(_ d: Data) -> String {
        d.base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }
}

/// SHA-256 (FIPS 180-4).
enum SHA256 {
    private static let k: [UInt32] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ]

    static func empreinte(_ donnees: Data) -> Data {
        var h: [UInt32] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19]
        var m = [UInt8](donnees)
        let bits = UInt64(m.count) * 8
        m.append(0x80)
        while m.count % 64 != 56 { m.append(0) }
        for i in (0..<8).reversed() { m.append(UInt8(truncatingIfNeeded: bits >> (UInt64(i) * 8))) }

        func droite(_ x: UInt32, _ n: UInt32) -> UInt32 { (x >> n) | (x << (32 - n)) }
        for bloc in stride(from: 0, to: m.count, by: 64) {
            var w = [UInt32](repeating: 0, count: 64)
            for i in 0..<16 {
                let o = bloc + i * 4
                w[i] = UInt32(m[o]) << 24 | UInt32(m[o + 1]) << 16 | UInt32(m[o + 2]) << 8 | UInt32(m[o + 3])
            }
            for i in 16..<64 {
                let s0 = droite(w[i - 15], 7) ^ droite(w[i - 15], 18) ^ (w[i - 15] >> 3)
                let s1 = droite(w[i - 2], 17) ^ droite(w[i - 2], 19) ^ (w[i - 2] >> 10)
                w[i] = w[i - 16] &+ s0 &+ w[i - 7] &+ s1
            }
            var v = h
            for i in 0..<64 {
                let s1 = droite(v[4], 6) ^ droite(v[4], 11) ^ droite(v[4], 25)
                let ch = (v[4] & v[5]) ^ (~v[4] & v[6])
                let t1 = v[7] &+ s1 &+ ch &+ k[i] &+ w[i]
                let s0 = droite(v[0], 2) ^ droite(v[0], 13) ^ droite(v[0], 22)
                let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2])
                let t2 = s0 &+ maj
                v = [t1 &+ t2, v[0], v[1], v[2], v[3] &+ t1, v[4], v[5], v[6]]
            }
            for i in 0..<8 { h[i] = h[i] &+ v[i] }
        }
        return Data(h.flatMap { x in [UInt8(x >> 24), UInt8(truncatingIfNeeded: x >> 16), UInt8(truncatingIfNeeded: x >> 8), UInt8(truncatingIfNeeded: x)] })
    }
}
