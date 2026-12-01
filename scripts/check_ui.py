"""Smoke test the packaged interface with an isolated desktop IPC adapter."""
import argparse
import mimetypes
from pathlib import Path
from urllib.parse import urlsplit
from playwright.sync_api import sync_playwright

root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser()
parser.add_argument("--chromium", help="optional installed Chromium executable")
parser.add_argument("--screenshot", type=Path)
args = parser.parse_args()
with sync_playwright() as p:
    browser = p.chromium.launch(executable_path=args.chromium, headless=True,
                                args=["--no-sandbox", "--disable-dev-shm-usage", "--disable-gpu", "--no-zygote", "--single-process"])
    page = browser.new_page(viewport={"width": 1160, "height": 770}, device_scale_factor=1)
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    def route(request):
        path = root / "ui" / (urlsplit(request.request.url).path.lstrip("/") or "index.html")
        if path.is_file():
            request.fulfill(path=str(path), content_type=mimetypes.guess_type(path)[0] or "application/octet-stream")
        else:
            request.abort()
    page.route("http://framefold.localhost/**", route)
    page.add_init_script("window.calls=[];window.ipc={postMessage:s=>window.calls.push(JSON.parse(s))}")
    page.goto("http://framefold.localhost/index.html")
    page.evaluate("document.fonts.ready")
    page.wait_for_timeout(350)
    assert page.evaluate('document.fonts.check("18px Lora") && document.fonts.check("14px Poppins")')
    if args.screenshot:
        page.screenshot(path=str(args.screenshot))
    page.get_by_role("button", name="Max compression").click()
    assert page.locator('[data-mode=slow]').get_attribute('aria-pressed') == 'true'
    page.get_by_role('button',name='Browse folders').click()
    assert page.evaluate("calls.at(-1).action==='folder'")
    page.evaluate("receive({type:'folder',id:1,name:'Trip',root:'D:/Trip',canCopy:true,count:2,skip:0})")
    assert page.get_by_role("dialog").is_visible()
    page.get_by_role('button',name='Queue folder').click()
    assert page.evaluate("calls.at(-1).replace===false")
    page.evaluate("receive({type:'add',rows:[{id:3,name:'Trip.mov',path:'D:/Trip/Trip.mov',group:'D:/Trip',dest:'New folder',size:1200000}]})")
    page.locator('#start').click()
    assert page.evaluate("calls.at(-1).mode==='slow'")
    page.evaluate("receive({type:'job',id:3,data:{stage:'Encoding',pct:42,fps:90,speed:3,eta:4,bytes:700,encoder:'av1_nvenc'}})")
    assert page.get_by_role('progressbar').get_attribute('aria-valuenow')=='42'
    page.locator('#pause').click()
    assert page.evaluate("calls.at(-1).on===true")
    page.locator('#pause').click()
    page.evaluate("receive({type:'done',id:3,data:{stage:'Compressed',size:1200000,after:470000,output:'D:/Trip compressed/Trip.mkv'}});receive({type:'end'})")
    for view in ['queue','groups','hardware','history','about','dashboard']:
        page.locator('nav [data-view='+view+']').click()
        assert page.locator('[aria-current=page]').get_attribute('data-view')==view
    page.set_viewport_size({'width':720,'height':525})
    assert page.evaluate('document.documentElement.scrollWidth<=innerWidth')
    page.locator('[data-details="3"]').click()
    assert page.get_by_role('dialog').is_visible()
    page.keyboard.press('Escape')
    # Telemetry has a fixed scale and remains independent of FFmpeg progress.
    page.evaluate("receive({type:'gpuUsage',percent:0});receive({type:'gpuUsage',percent:50})")
    assert page.locator('#rate').inner_text() == '50%'
    trace = page.locator('#signal').get_attribute('d')
    assert trace.endswith('180.0 25.0') and '47.0' in trace
    page.evaluate("receive({type:'job',id:3,data:{speed:6}})")
    assert page.locator('#signal').get_attribute('d') == trace
    page.evaluate("receive({type:'gpuUsage',percent:null})")
    assert page.locator('#rate').inner_text() == 'N/A'
    page.evaluate("receive({type:'gpuUsage',percent:100})")
    assert page.locator('#signal').get_attribute('d').endswith('M180.0 3.0 h0.1')
    page.evaluate("""receive({type:'add',rows:Array.from({length:200}, (_,i)=>({
        id:i+10, name:'Long name '.repeat(24)+i+'.mp4',path:'D:/Clips/'+i+'.mp4',
        dest:'Beside original', size:25000000}))})""")
    # Playwright's click auto-scroll can conceal this regression. Hit-test in
    # viewport coordinates before each click or scroll.
    for width, height in [(320,320),(360,320),(540,420),(720,525),(1024,500),
                          (1280,720),(1366,768),(1920,1080)]:
        page.set_viewport_size({'width':width,'height':height})
        for view in ['dashboard','queue']:
            page.locator('nav [data-view='+view+']').click()
            def footer_position():
                return page.evaluate("""() => {
                    const b = document.querySelector('#start'), r=b.getBoundingClientRect();
                    const hit = document.elementFromPoint(r.x+r.width/2,r.y+r.height/2);
                    if (r.x<0 || r.y<0 || r.right>innerWidth || r.bottom>innerHeight ||
                        !b.contains(hit) || b.disabled) return -1;
                    return b.closest('footer').getBoundingClientRect().top;
                }""")
            top = footer_position()
            assert top >= 0, (width,height,view,'Compress all obscured')
            assert page.evaluate('document.documentElement.scrollWidth <= innerWidth')
            scroll = page.evaluate("""() => {
                const c=document.querySelector('#content'); c.scrollTop=c.scrollHeight;
                return c.scrollTop;
            }""")
            if view=='queue':
                assert scroll>0 and page.locator('#secondary .row').count()==201
                assert page.evaluate("""() => {
                    const c=document.querySelector('#content').getBoundingClientRect();
                    const r=document.querySelector('#secondary .row:last-child').getBoundingClientRect();
                    return r.top>=c.top && r.bottom<=c.bottom;
                }"""), (width, height, 'final item unreachable')
            assert footer_position() == top, (width,height,view,'footer moved')
        page.locator('#start').click()
        assert page.evaluate("calls.at(-1).action==='start' && calls.at(-1).ids.length===200")
        page.evaluate("receive({type:'end'})")
    assert not errors, errors
    browser.close()
    print('Desktop interface smoke test passed.')
