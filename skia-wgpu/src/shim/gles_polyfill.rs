//! Rewrites Skia's WGSL around built-in functions that `wgpu`'s GL backend cannot translate for
//! OpenGL ES 3.0 and WebGL2.
//!
//! The GL backend translates WGSL to GLSL with naga. naga writes WGSL's `ldexp` as GLSL's `ldexp`,
//! which GLSL ES only has from version 3.10, so the GLSL compiler of WebGL2 rejects the shader.
//! Skia's tessellating render steps call `ldexp` with a scalar (`sksl_graphite_vert.sksl`).
//!
//! The rewrite calls a WGSL function of the module's own instead, `x * exp2(f32(e))`. That is
//! exact as long as the result is a normal float, which holds for the small exponents that the
//! tessellation shaders use.

use std::borrow::Cow;

/// The name of the replacement function, which a WGSL module from Skia does not use itself.
const LDEXP: &str = "skia_wgpu_ldexp";

/// `code` with every call of `ldexp` replaced by a call of a function that the result appends.
/// Code without `ldexp` is returned unchanged.
pub fn polyfill(code: &str) -> Cow<'_, str> {
    let mut out = String::new();
    let mut rest = 0;
    for (at, _) in code.match_indices("ldexp(") {
        // `frexp_ldexp(` or `my_ldexp(` is another identifier.
        let in_identifier = code[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_');
        if !in_identifier {
            out.push_str(&code[rest..at]);
            out.push_str(LDEXP);
            rest = at + "ldexp".len();
        }
    }
    if rest == 0 {
        return Cow::Borrowed(code);
    }
    out.push_str(&code[rest..]);
    // Declarations at module scope may follow their uses, and the module's `enable` directives
    // must stay first.
    out.push_str(&format!(
        "\nfn {LDEXP}(x: f32, e: i32) -> f32 {{ return x * exp2(f32(e)); }}\n"
    ));
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::polyfill;

    #[test]
    fn replaces_calls_but_not_longer_identifiers() {
        let code = "fn f() { let a = ldexp(x, 2); let b = my_ldexp(y); }";
        let result = polyfill(code);
        assert!(result.contains("let a = skia_wgpu_ldexp(x, 2);"));
        assert!(result.contains("my_ldexp(y)"));
        assert!(result.contains("fn skia_wgpu_ldexp(x: f32, e: i32)"));
    }

    #[test]
    fn leaves_code_without_ldexp_borrowed() {
        assert!(matches!(
            polyfill("fn f() {}"),
            std::borrow::Cow::Borrowed(_)
        ));
    }
}
