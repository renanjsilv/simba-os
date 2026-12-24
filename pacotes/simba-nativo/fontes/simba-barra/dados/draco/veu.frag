#version 300 es
precision highp float;
// Degradê vertical de uma cor só: opacidade a0 no alto, a1 em `meio`, a2 no pé.
uniform float r;
uniform float g;
uniform float b;
uniform float a0;
uniform float a1;
uniform float a2;
uniform float meio;
in vec2 qt_TexCoord0;
out vec4 fragColor;
void main() {
    float y = qt_TexCoord0.y;
    float a = y < meio ? mix(a0, a1, y / meio) : mix(a1, a2, (y - meio) / (1.0 - meio));
    fragColor = vec4(vec3(r, g, b) * a, a);
}
