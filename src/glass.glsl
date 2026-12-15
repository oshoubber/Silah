#version 330 core
uniform vec4 windowSize, pane, style;
out vec4 outputColor;

uniform sampler2D velocity;
vec2 current(vec2 uv) {
    return texture(velocity,uv).xy;
}
// Lagoon in linear light. Pale mint marks the fastest currents.
vec3 pool(vec2 uv, float frost) {
    vec2 v=current(uv);
    if(frost>0.) {
        vec2 d=vec2(2.5)/vec2(textureSize(velocity,0));
        v=v*.4+(current(uv+d)+current(uv-d)+current(uv+vec2(d.x,-d.y))+current(uv+vec2(-d.x,d.y)))*.15;
    }
    float speed=length(v)*1.35;
    float level=speed<.75?speed:.75+.25*tanh(4.*(speed-.75));
    vec3 slow=vec3(14.,116.,144.)/255.,mid=vec3(45.,212.,191.)/255.,fast=vec3(204.,251.,241.)/255.;
    float k=clamp(3.*level-.5,0.,2.);
    vec3 ink=sqrt(mix(mix(slow*slow,mid*mid,min(k,1.)),fast*fast,max(k-1.,0.)));
    ink=mix(ink,min(ink*1.8+.06,vec3(1.)),1.-exp(-1.2*max(speed-.75,0.)));
    vec3 base=vec3(.009,.022,.032);
    return mix(base,ink,(level+.40*level*(1.-level))*(.94-.44*frost));
}
void main(){
    vec2 size=pane.zw/windowSize.z;
    vec2 p=(gl_FragCoord.xy-pane.xy)/windowSize.z;
    vec2 q=p-size*.5;
    float radius=min(style.x,min(size.x,size.y)*.5);
    vec2 d=abs(q)-size*.5+radius;
    float sd=length(max(d,0.))+min(max(d.x,d.y),0.)-radius;
    float aa=sd*windowSize.z;
    float alpha=(1.-smoothstep(-.7,.7,aa))*style.z;
    if(style.w!=0.) {
        // The signed span points inward from the scrolling edge, in UI points.
        float y=(windowSize.y-gl_FragCoord.y)/windowSize.z;
        alpha*=1.-smoothstep(0.,1.,(y-windowSize.w)/style.w);
    }
    if(alpha<=.0)discard;
    vec2 uv=gl_FragCoord.xy/windowSize.xy;
    vec3 c;
    if(style.y<0.) {
        c=pool(uv,0.);
        // A soft scrim protects labels and caption buttons when a crest
        // crosses the header. The fluid itself has no pointer input.
        float side=1.-smoothstep(170.,min(365.,size.x*.45),min(p.x,size.x-p.x));
        float top=1.-smoothstep(122.,211.,size.y-p.y);
        float foot=1.-smoothstep(18.,82.,p.y);
        c*=1.-.68*side*top-.72*foot;
        // Keep the window and status area borderless. Only cards have glass rims.
    }
    else{
        float frost=style.y*.72+.02;
        // Fade each component to zero before crossing the pane's center.
        // A normalized sign vector jumps at both axes and at the inner rim.
        vec2 inset=size*.5-abs(q);
        vec2 band=min(vec2(max(radius,16.)),size*.5);
        vec2 bend=sign(q)*(1.-smoothstep(vec2(0.),band,inset));
        float edge=exp(min(sd,0.)*.19);
        vec2 shifted=uv-(edge*25.+2.)*bend*windowSize.z/windowSize.xy;
        c=pool(shifted,.9);
        float diag=dot(p/size,vec2(.59,-.41))+.41;
        c=mix(c,vec3(.047,.074,.095),frost);
        c+=vec3(.86,.95,1.)*(.02+.056*pow(1.-diag,3.)+.013*diag);
        float rim=exp(-pow(abs(aa+.63)*1.16,2.));
        c+=vec3(.63,.83,.94)*(rim*(.13+.43*pow(1.-diag,2.)+.14*pow(diag,5.))+.025*edge);
    }
    outputColor=vec4(c*alpha,alpha);
}
