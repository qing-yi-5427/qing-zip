'use strict'
const $=(selector,scope=document)=>scope.querySelector(selector)
const $$=(selector,scope=document)=>[...scope.querySelectorAll(selector)]
const header=$('header'), menu=$('.menu'), en=document.documentElement.lang==='en'
const reduced=matchMedia('(prefers-reduced-motion: reduce)')
const onScroll=()=>header.classList.toggle('scrolled',scrollY>18)
onScroll()
addEventListener('scroll',onScroll,{passive:true})
function openMenu(open){
  menu.setAttribute('aria-expanded',open)
  header.classList.toggle('open',open)
}
menu.onclick=e=>{
  const open=!header.classList.contains('open')
  openMenu(open)
  if(open&&e.detail===0)$('nav a').focus()
}
document.addEventListener('click',e=>{if(!menu.contains(e.target))openMenu(false)})
document.addEventListener('keydown',e=>{
  if(e.key==='Escape'&&header.classList.contains('open')){openMenu(false);menu.focus()}
})
header.addEventListener('focusout',e=>{if(e.relatedTarget&&!header.contains(e.relatedTarget))openMenu(false)})
matchMedia('(max-width:800px)').addEventListener('change',()=>openMenu(false))

if($('#tour')) initTour()
function initTour(){
  const tour=$('#tour'), slides=$$('.slide'), labels=$$('.select'), captions=$$('.caption')
  const viewer=$('.viewer'), viewport=$('.viewport'), full=$('img',viewport),zoom=$('.zoom')
  const toggle=$('.toggle')
  let index=0,interval,swiped=false
  function setZoom(on){
    zoom.setAttribute('aria-pressed',on)
    viewport.classList.toggle('actual',on)
    if(on){
      viewport.scrollLeft=(full.offsetWidth-viewport.offsetWidth)/2
      viewport.scrollTop=(full.offsetHeight-viewport.offsetHeight)/2
    }
  }
  function show(next){
    index=(next+slides.length)%slides.length
    slides.forEach((s,i)=>{
      const active=i===index
      s.classList.toggle('active',active)
      s.setAttribute('aria-hidden',!active)
      s.tabIndex=active?0:-1
      labels[i].setAttribute('aria-pressed',active)
      captions[i].hidden=!active
    })
    if(viewer.open){
      setZoom(false)
      full.src=slides[index].href
      full.alt=$('img',slides[index]).alt
      $('.view-title').textContent=(index+1)+' / '+slides.length+'　'+labels[index].textContent
    }
  }
  function stop(){
    clearInterval(interval)
    interval=null
    tour.classList.remove('playing')
    toggle.setAttribute('aria-label',en?'Play tour':'播放导览')
  }
  function play(restart){
    stop()
    tour.classList.add('present')
    if(restart||index===slides.length-1)show(0)
    tour.classList.add('playing')
    toggle.setAttribute('aria-label',en?'Pause tour':'暂停导览')
    interval=setInterval(()=>{
      if(index===slides.length-1)stop()
      else show(index+1)
    },5000)
  }
  function select(next){stop();show(next)}
  function expand(){
    stop()
    viewer.showModal()
    show(index)
    $('.close').focus()
  }
  const launch=$('.play-tour')
  launch.addEventListener('click',e=>{
    if(e.ctrlKey||e.metaKey||e.shiftKey)return
    e.preventDefault()
    if(location.hash!=='#tour')history.pushState(null,'','#tour')
    play(true)
    tour.scrollIntoView({block:'start'})
    toggle.focus({preventScroll:true})
  })
  toggle.onclick=()=>interval?stop():play(false)
  labels.forEach((el,i)=>el.onclick=()=>select(i))
  for(const b of $$('.next'))b.onclick=()=>select(index+1)
  for(const b of $$('.prev'))b.onclick=()=>select(index-1)
  for(const s of slides)s.onclick=e=>{
    if(e.ctrlKey||e.metaKey||e.shiftKey)return
    e.preventDefault()
    if(!swiped)expand()
  }
  $('.expand').onclick=expand
  $('.close').onclick=()=>viewer.close()
  zoom.onclick=()=>setZoom(!viewport.classList.contains('actual'))
  full.onclick=()=>{if(!swiped)zoom.click()}
  document.addEventListener('keydown',e=>{
    if(e.altKey||e.metaKey||e.ctrlKey||(!viewer.open&&!tour.contains(document.activeElement)))return
    if(e.key==='ArrowLeft'||e.key==='ArrowRight'){
      e.preventDefault()
      const focusOnSlide=document.activeElement.matches('.slide')
      select(index+(e.key==='ArrowLeft'?-1:1))
      if(focusOnSlide)slides[index].focus({preventScroll:true})
    }
  })
  for(const region of [$('.slides'),viewport]){
    let start
    region.addEventListener('touchstart',e=>{
      swiped=false
      start=e.touches.length===1&&!region.classList.contains('actual')?e.touches[0]:null
    },{passive:true})
    region.addEventListener('touchend',e=>{
      if(!start||e.touches.length)return
      const dx=e.changedTouches[0].clientX-start.clientX,dy=e.changedTouches[0].clientY-start.clientY
      if(Math.abs(dx)>42&&Math.abs(dx)>Math.abs(dy)*1.3){
        swiped=true
        select(index+(dx<0?1:-1))
        setTimeout(()=>{swiped=false},350)
      }
      start=null
    },{passive:true})
  }
  document.addEventListener('visibilitychange',()=>{if(document.hidden)stop()})
  const observer=new IntersectionObserver(([entry])=>{
    if(!entry.isIntersecting){
      if(interval)stop()
      if(entry.boundingClientRect.top>0)tour.classList.remove('present')
    }
  })
  observer.observe(tour)
  const options=$$('[data-mode]'), results=$$('.result')
  const stack=$('.stack'),unpack=$('.unpack'),paths=$$('#example-path span')
  function showResult(control,output){
    const bottom=output.getBoundingClientRect().bottom
    const top=control.getBoundingClientRect().top-header.offsetHeight-20
    // Keep both the controls and their output in sight on a small screen.
    if(bottom>innerHeight-12&&top>0)scrollBy({top:Math.min(top,bottom-innerHeight+22)})
  }
  let timer
  function depth(level){
    stack.classList.toggle('opened',level!==0)
    stack.classList.toggle('done',level===2)
    paths.forEach((p,i)=>p.hidden=level!==i)
    $$('span',unpack).forEach((span,i)=>span.hidden=i===0?level!==0:level===0)
  }
  unpack.onclick=()=>{
    clearTimeout(timer)
    if(stack.classList.contains('opened'))depth(0)
    else if(reduced.matches)depth(2)
    else{
      depth(1)
      timer=setTimeout(()=>depth(2),1150)
    }
    showResult(unpack,stack)
  }
  options.forEach((button,mode)=>button.onclick=()=>{
    $('.experiment').dataset.choice=mode
    options.forEach((el,i)=>{
      el.setAttribute('aria-pressed',mode===i)
      results[i].hidden=mode!==i
    })
    showResult($('.choices'),$('.outcome'))
  })
}

// Render the light trails in world coordinates, with a capped pixel budget.
// A single still frame also works for visitors who prefer reduced motion.
if($('#waves')) startSky()
function startSky(){
  const canvas=$('#waves'),ctx=canvas.getContext('2d'),stage=$('.hero'),scene=$('.scene')
  if(!ctx)return
  let seed=5713
  const rnd=()=>((seed=Math.imul(16807,seed)>>>0)/4294967296)
  const stars=Array.from({length:670},()=>[rnd(),rnd(),rnd()**3*1.28+.24,rnd()*6.28])
  let w,h,phone,x=0,y=0,tx=0,ty=0,visible=true,frame,last=0,time=0
  const gradient=(stops)=>{
    const g=ctx.createLinearGradient(0,0,w,0)
    for(const [offset,color] of stops)g.addColorStop(offset,color)
    return g
  }
  let spectrum,glow
  function resize(){
    w=canvas.clientWidth
    h=canvas.clientHeight
    phone=w<=800
    if(!w||!h)return
    const scale=Math.min(devicePixelRatio,1.75,Math.sqrt(2900000/(w*h)))
    canvas.width=Math.ceil(w*scale)
    canvas.height=Math.ceil(h*scale)
    ctx.setTransform(scale,0,0,scale,0,0)
    spectrum=gradient([[0,'#428dff'],[.17,'#2364ed'],[.36,'#3f86fd'],[.57,'#61bcff'],[.75,'#536aff'],[.92,'#8760ff'],[1,'#baa2ff']])
    glow=gradient([[0,'#0055ff'],[.26,'#00339c'],[.52,'#0a72ff'],[.74,'#154bff'],[1,'#642efa']])
    paint()
  }
  const {sin,cos,PI}=Math
  function path(band,v){
    const t=time*.36
    // Two long curves converge at the lower left of the glass cube.
    const a=phone ? .68 : .49
    const phase=sin(t+.25*band)
    const lift=phone?.11:.24
    const bend=.024*sin(t*1.27+band)+y*.025
    const start=h*(a+band*.094+v*.24+phase*.035)
    const end=h*(a-lift+band*.22+v*.31-bend)
    ctx.beginPath()
    ctx.moveTo(-.05*w,start)
    const kneeX=w*(.63+phase*.05)
    const kneeY=h*((phone?.72:.65)+v*.125-band*.048+bend)
    const controlX=w*(.51+v*.10+phase*.032+x*.015)
    const controlY=h*((phone?.85:.82)+v*.03-band*.11)
    ctx.bezierCurveTo(w*(.18+x*.015),h*(.89+v*.08+band*.14+bend),controlX,controlY,kneeX,kneeY)
    ctx.bezierCurveTo(2*kneeX-controlX,2*kneeY-controlY,
      w*(.93+x*.04),h*(a+.03+phase*.07+band*.045+v*.28),w*1.07,end)
  }
  function paint(){
    if(!w||!h)return
    ctx.clearRect(0,0,w,h)
    ctx.globalCompositeOperation='lighter'
    const starCount=phone?225:stars.length
    for(let i=0;i<starCount;i++){
      const [u,v,r,angle]=stars[i]
      const sx=u*w+(sin(time*.21+angle)*7+x*9)*r,sy=v*h+(cos(time*.28+angle)*12+y*8)*r
      const alpha=(.55+.38*sin(angle+time*.68))*(r*.47+.18)
      ctx.globalAlpha=alpha*((phone?v<.42:u<.43&&v<.56)?.45:1)
      if(r>1){
        const g=ctx.createRadialGradient(sx,sy,0,sx,sy,r*6)
        g.addColorStop(0,'#53aaff92');g.addColorStop(.35,'#328fff31');g.addColorStop(1,'#2871ff00')
        ctx.fillStyle=g
        ctx.fillRect(sx-r*6,sy-r*6,r*12,r*12)
      }
      ctx.beginPath()
      ctx.fillStyle=i%3?'#a3ccff':'#dedbff'
      ctx.arc(sx,sy,r*.81,0,2*PI)
      ctx.fill()
    }
    for(let band=0;band<2;band++){
      // A stack of low-opacity strokes lets the two ribbons emit their own bloom.
      path(band,0)
      for(const [width,power] of [[158,.014],[133,.016],[110,.018],[87,.022],[72,.026],[56,.03],[43,.036],[30,.038],[22,.046],[16,.056],[11,.072],[7,.083],[4,.12],[2,.22],[1,.60]]){
        ctx.globalAlpha=power*(band?.65:1)
        ctx.strokeStyle=width>5?glow:spectrum
        ctx.lineWidth=width>2?width*(phone?.56:1):width
        ctx.stroke()
      }
      ctx.strokeStyle=spectrum
      for(let i=0;i<60;i++){
        const p=i/60
        const v=(band?-1:1)*(.69*p*p+.013)
        path(band,v)
        ctx.lineWidth=.9+1.8*p
        ctx.globalAlpha=(.088-.08*p)*(band?.68:.9)
        ctx.stroke()
      }
    }
    ctx.globalAlpha=1
    ctx.globalCompositeOperation='source-over'
    scene.style.setProperty('--x',x*13+'px')
    scene.style.setProperty('--y',y*10+'px')
  }
  function tick(now){
    const delta=now-last
    if(delta>1000/30-1){
      time+=Math.min(delta/1000,.06)
      last=now
      x+=(tx-x)*.085
      y+=(ty-y)*.085
      paint()
    }
    frame=requestAnimationFrame(tick)
  }
  function update(){
    cancelAnimationFrame(frame)
    if(reduced.matches){x=y=tx=ty=0;paint()}
    else if(visible&&!document.hidden)frame=requestAnimationFrame(tick)
  }
  stage.addEventListener('pointermove',e=>{
    if(reduced.matches||e.pointerType!=='mouse')return
    tx=(e.clientX/innerWidth-.5)*2
    ty=(e.clientY/innerHeight-.5)*2
  },{passive:true})
  stage.addEventListener('pointerleave',()=>{tx=ty=0})
  new IntersectionObserver(([entry])=>{visible=entry.isIntersecting;update()}).observe(stage)
  new ResizeObserver(resize).observe(canvas)
  reduced.addEventListener('change',update)
  document.addEventListener('visibilitychange',update)
  resize()
  update()
}
