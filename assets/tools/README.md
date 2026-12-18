# Tool logos

Logos identify the decompilers in the sample tables and the three-metric view.
They are the projects' own marks and remain their owners' trademarks; FreshBench
uses them only for identification and does not imply endorsement. Each file was
fetched from the upstream source below and minified for the page. Where an
upstream publishes only a raster mark, the file says how the SVG was derived.

`tool-logos.css` inlines these SVGs as CSS data URIs for
`report::tool_badge`; regenerate it when a file here changes (the class selector
is `.tool-badge[data-tool="<name>"]`, with `ghidra-rs` sharing `ghidra` and
`r2sleigh` sharing `radare2`).

| tool | file | upstream source |
|---|---|---|
| fission | `fission.svg` | `fission-systems/Fission@b388a210eaa8ee2881ae3074a51d44bf521afa76` `docs/assets/branding/fission-mark.svg` |
| ghidra | `ghidra.svg` | Official Ghidra logo, Ryan Kurtz, Apache-2.0: `NationalSecurityAgency/ghidra` discussion #3709, via `https://commons.wikimedia.org/wiki/File:Ghidra_logo.svg` |
| ghidra-rs | `ghidra-rs.svg` | Copy of `ghidra.svg`: `koute/ghidra-decompiler@268c3a406d8d964bc00ae2ead4d3e1e1373aaa27` publishes no separate logo; it is a Rust port of the Ghidra decompiler |
| angr | `angr.svg` | `angr/angr.io-next@72dbcf3e3fb10e5499dc576fe8fef791ced5f807` `src/assets/logo.svg` |
| kuna | `kuna.svg` | `Noelo-Lab/kuna@a605d7fa016de8e30014adff27a84a3848be93bf` `integrations/web/assets/img/kuna-mark.svg` |
| borer | `borer.svg` | `imjustprism/borer@baaf514b1387f99eff72405facaf2adbb1a8597d` `brand/mark.svg`; the dark-mode media query was flattened to the mark's dark stroke |
| unlace | `unlace.svg` | `coleleavitt/unlace@1ba1592667ee7acc84c627cf76346988cdf15be1` `integrations/web/assets/img/unlace-mark.svg` |
| reko | `reko.svg` | Official `reko.svg` embedded in `https://uxmal.github.io/reko/` (Inkscape source, repo `uxmal/reko@1f5f279593b8645546f806d6bfabbe72050cb9b7`) |
| revng | `revng.svg` | `revng/revng@bb735a4cc038168918d2d478d3e75d258bc669e2` `share/doc/revng/assets/logo.svg` (MIT) |
| radare2 | `radare2.svg` | `radareorg/radare2@d758e40a2d7d70d0174fd183935d14239540f659` `doc/images/r2.svg` |
| r2sleigh | `r2sleigh.svg` | Copy of `radare2.svg`: `radareorg/r2sleigh@1b2548bbd369ec1d8e2bf5656ca2bd5c165eb0e4` has no separate mark; it is a radareorg project |
| manifold | `manifold.svg` | `changliu98/manifold@8c16d4c7f727817ca82344b208898fc469c3aee1` `assets/manifold-logo-circle.svg`; its embedded PNG was resampled to 128×128, keeping the circle clip |
| r2dec | `r2dec.svg` | `wargio/r2dec-js@32ada0dc8bffd1e3ec55d6134531eaae244502ed` `r2dec.png`: the star mark cropped from the official raster logo and traced to SVG paths |
| zword | `zword.svg` | `sai2fast/zword@1d2f55fbc66bf86f6896452122d0f94e26955190` `docs/assets/zword-logo.png`: official raster resampled to 128×128 and embedded in an SVG |
| b2r2 | `b2r2.svg` | Official `https://b2r2.org/images/b2r2-2d-white.png` (`B2R2-org/B2R2` README): traced to SVG paths |

The checked-in files are minified; comments, editor metadata and the
`<title>`/`role`/`aria-*` attributes were dropped because the badge is
`aria-hidden` and the tool name is the adjacent text. No logo carries a script.
