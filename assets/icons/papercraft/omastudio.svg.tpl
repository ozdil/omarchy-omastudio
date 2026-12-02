<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 512 512">
  <title>OmaStudio</title>
  <desc>A medium-format camera seen from the front: a camera body with a pentaprism hump and a shutter release in the highlight, a raised pale lens barrel around glass in the main color with six hexagonal aperture blades and a catchlight, each piece with a hard shadow.</desc>
  <defs>
    <linearGradient id="main" x1="0" y1="0" x2="1" y2="1">
      <stop stop-color="{{ icon_main }}"/>
      <stop offset="1" stop-color="{{ icon_main_end }}"/>
    </linearGradient>
  </defs>
  <g transform="translate(256 256) scale(1.2) translate(-256 -256)">
    <!-- Shutter release button on the top-right shoulder, peeking behind the body. -->
    <rect x="362" y="130" width="48" height="28" rx="10" fill="{{ icon_mark }}"/>
    <!-- Unified camera body and pentaprism silhouette; one hard shadow, as Hype's slides. -->
    <path d="M100 148H162Q172 148 177 140L192 116Q197 108 207 108H305Q315 108 320 116L335 140Q340 148 350 148H412A28 28 0 0 1 440 176V376A28 28 0 0 1 412 404H100A28 28 0 0 1 72 376V176A28 28 0 0 1 100 148Z" fill="{{ icon_shadow }}" transform="translate(0 8)"/>
    <path d="M100 148H162Q172 148 177 140L192 116Q197 108 207 108H305Q315 108 320 116L335 140Q340 148 350 148H412A28 28 0 0 1 440 176V376A28 28 0 0 1 412 404H100A28 28 0 0 1 72 376V176A28 28 0 0 1 100 148Z" fill="{{ icon_body }}" stroke="{{ icon_edge }}" stroke-width="3"/>
    <!-- Pentaprism viewfinder bar and tactile left handgrip. -->
    <rect x="226" y="122" width="60" height="14" rx="7" fill="{{ icon_edge }}"/>
    <rect x="98" y="204" width="16" height="144" rx="8" fill="{{ icon_ink }}" opacity=".45"/>
    <!-- Studio metering indicator dot, raised off the top-right front plate. -->
    <circle cx="398" cy="194" r="14" fill="{{ icon_shadow }}" transform="translate(0 4)"/>
    <circle cx="398" cy="194" r="14" fill="{{ icon_mark }}"/>
    <!-- Raised lens barrel, main-color optical glass, and six-blade leaf-shutter aperture. -->
    <circle cx="256" cy="276" r="104" fill="{{ icon_shadow }}" transform="translate(0 8)"/>
    <circle cx="256" cy="276" r="86" fill="url(#main)"/>
    <!-- Six tangential aperture blades terminating at r=84, trimmed cleanly under the r=82 collar without a clipPath. -->
    <path d="M290.6 276L242.8 359M273.3 306H177.5M238.7 306L190.8 223.1M221.4 276L269.2 193M238.7 246H334.5M273.3 246L321.2 328.9" fill="none" stroke="{{ icon_contrast }}" stroke-opacity=".55" stroke-width="8" stroke-linecap="butt"/>
    <!-- Hexagonal dark optical pupil and crisp specular catchlight. -->
    <path d="M290.6 276L273.3 306H238.7L221.4 276L238.7 246H273.3Z" fill="{{ icon_contrast }}" stroke="{{ icon_contrast }}" stroke-width="6" stroke-linejoin="round"/>
    <circle cx="244" cy="264" r="9" fill="{{ icon_paper }}" opacity=".9"/>
    <!-- Outer pale lens collar laid over the blade ends via evenodd so every SVG renderer trims them cleanly. -->
    <path d="M256 172A104 104 0 1 0 256 380A104 104 0 1 0 256 172ZM256 194A82 82 0 1 0 256 358A82 82 0 1 0 256 194Z" fill="{{ icon_paper }}" fill-rule="evenodd"/>
    <circle cx="256" cy="276" r="104" fill="none" stroke="{{ icon_edge }}" stroke-width="3"/>
  </g>
</svg>
