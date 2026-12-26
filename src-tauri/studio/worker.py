"""One local job. Only the Rust supervisor supplies paths, inputs and model names."""
import asyncio, json, os, shutil, socket, subprocess, sys, time, uuid
from pathlib import Path

# The portable interpreter is a separate process. No ComfyUI imports in our client.
guard = """
import sys, runpy
def offline(event,args):
    if event in ('socket.bind', 'socket.connect') and args[0].family in (2, 23):
        if args[1][0] not in ('127.0.0.1', '::1'):
            raise PermissionError('Loopback only')
    if event == 'socket.getaddrinfo' and args[0] not in (None, 'localhost','127.0.0.1','::1'):
        raise PermissionError('Local names only')
sys.addaudithook(offline)
"""
exec(guard)

def emit(p, stage, **extra):
    print(json.dumps(dict(percent=p, stage=stage, **extra)), flush=True)

def mesh_graph(node, g, names, image, seed):
    model = node('UNETLoader', unet_name=names[0], weight_dtype='default')
    vision = node('CLIPVisionLoader', clip_name=names[1])
    shape = node('VAELoader', vae_name=names[2])
    texture = node('VAELoader', vae_name=names[3])
    def output(link, i):
        return [link[0],i]
    def condition(link):
        return dict(positive=link,negative=output(link,1))
    def tune(start, multiplier):
        c = node("CFGOverride", model=model, cfg=1., start_percent=start, end_percent=1.)
        return node("RescaleCFG", model=c, multiplier=multiplier)
    def sample(m, cond, latent, steps, scale):
        return node("KSampler", model=m, seed=seed, steps=steps, cfg=scale, sampler_name="euler",
                    scheduler="normal", latent_image=latent, denoise=1., **condition(cond))
    cond = node("Trellis2Conditioning", clip_vision_model=vision, image=image)
    flow = node("ModelSamplingSD3", model=tune(.667,.7), shift=5.)
    structure = sample(flow,cond,node("EmptyTrellis2LatentStructure",batch_size=1),12,7.5)
    voxel = node("VaeDecodeStructureTrellis2", samples=structure, vae=shape, resolution="32")
    stage = node("Trellis2ShapeStage", **condition(cond),voxel=voxel)
    geometry = sample(tune(.769,.5), stage, output(stage,2), 20, 7.5)
    mesh = node("VaeDecodeShapeTrellis", samples=geometry, vae=shape)
    tex = node("Trellis2TextureStage", **condition(stage), shape_latent=geometry)
    colors = node("VaeDecodeTextureTrellis", samples=sample(model,tex,output(tex,2),12,1.),
                  vae=texture, shape_subdivides=output(mesh,1))
    simple = node("DecimateMesh", mesh=mesh, target_face_count=65000, placement_mode="midpoint")
    uv = node("UnwrapMesh",mesh=simple,segmenter="pec",resolution=1024,padding=2,weld_distance=0.0002)
    maps = node("BakeTextureFromVoxel",mesh=uv,voxel_colors=colors,reference_mesh=mesh,texture_size=1024)
    result = node("ApplyTextureToMesh",mesh=uv,base_color=maps,metallic=output(maps,1),roughness=output(maps,2))
    node("SaveGLB",mesh=result,filename_prefix="object")
    return g

def finish_mesh(base,out):
    import struct
    [f] = (base/'output').glob('object*.glb')
    with f.open('rb') as h:
        magic,version,total,n,chunk = struct.unpack('<4sIIII',h.read(20))
        if magic!=b'glTF' or version!=2 or total!=f.stat().st_size or n>2**22 or chunk!=0x4e4f534a:
            raise ValueError("GLB 結構錯誤")
        doc=json.loads(h.read(n))
        faces=0
        for mesh in doc['meshes']:
            for prim in mesh['primitives']:
                faces+=doc['accessors'][prim['indices']]['count']//3
                if 'TEXCOORD_0' not in prim['attributes'] or 'baseColorTexture' not in doc['materials'][prim['material']]['pbrMetallicRoughness']:
                    raise ValueError("網格缺少貼圖")
        if not faces or not doc.get("images") or any('uri' in x for x in doc['images']+doc['buffers']):
            raise ValueError("缺少面或內嵌貼圖")
    shutil.copyfile(f,out)
    return dict(faces=faces)

def foreground(im):
    # Only suppress a pale border-connected background. Do not download a segmentation model.
    from PIL import Image, ImageDraw, ImageOps
    im.thumbnail((1024,1024))
    m=im.convert('L').point(lambda x: 255 if x>213 else 0)
    padded=ImageOps.expand(m,border=1,fill=255)
    ImageDraw.floodfill(padded,(0,0),128)
    mask=padded.crop((1,1,im.width+1,im.height+1)).point(lambda x:0 if x==128 else 255)
    if mask.getbbox():
        im=Image.composite(im,Image.new('RGB',im.size),mask).crop(mask.getbbox())
    return ImageOps.pad(im,(512,512),color='black')

def workflow(task):
    g = {}
    def node(cls, **inputs):
        key = str(len(g)+1)
        g[key] = dict(class_type=cls, inputs=inputs)
        return [key, 0]
    kind, seed = task["kind"], task["seed"]
    source = node('LoadImage', image="input.png") if kind != 'image' else None
    video = kind == "video"
    size = dict(width=task['width'], height=task['height'])
    names = [str(Path(p)) for p in task['names']]
    if kind == 'mesh':
        return mesh_graph(node, g, names, source, seed)
    model = node("UNETLoader", unet_name=names[0], weight_dtype="default")
    clip = node("CLIPLoader", clip_name=names[1], type="wan" if video else "flux2", device="default")
    vae = node("VAELoader", vae_name=names[2])
    pos = node("CLIPTextEncode", clip=clip, text=task["prompt"])
    if video:
        neg = node("CLIPTextEncode", clip=clip, text="過飽和，過曝，靜止畫面，模糊，低畫質，失真，扭曲，變形，條紋，亂碼，字幕，浮水印，抽象圖案，閃爍，雜訊，模糊的背景，色塊，混亂的構圖")
        model = node('ModelSamplingSD3', model=model, shift=5.0)
        latent = node('Wan22ImageToVideoLatent', **size, vae=vae, start_image=source, length=81, batch_size=1)
        sampled = node('KSampler', model=model, seed=seed, steps=20, cfg=5.0, sampler_name='uni_pc',
                       scheduler='simple', positive=pos, negative=neg, latent_image=latent, denoise=1.)
        pixels = node('VAEDecodeTiled', samples=sampled, vae=vae, tile_size=512, overlap=64,
                      temporal_size=32, temporal_overlap=8)
    else:
        neg = node("ConditioningZeroOut", conditioning=pos)
        # One independently encoded latent per reference. Keep the single-image workflow intact.
        for i in range(len(task["files"])):
            pixels = source if not i else node("LoadImage", image=f"input{i}.png")
            ref = node("VAEEncode", pixels=pixels, vae=vae)
            pos = node('ReferenceLatent', conditioning=pos, latent=ref)
            neg = node('ReferenceLatent', conditioning=neg, latent=ref)
        latent = node("EmptyFlux2LatentImage", **size, batch_size=1)
        sampler = node("KSamplerSelect", sampler_name="euler")
        noise = node("RandomNoise", noise_seed=seed)
        schedule = node("Flux2Scheduler", steps=4, **size)
        guider = node("CFGGuider", model=model, positive=pos, negative=neg, cfg=1.)
        sampled = node("SamplerCustomAdvanced", noise=noise, guider=guider, sampler=sampler,
                       sigmas=schedule, latent_image=latent)
        pixels = node("VAEDecode", samples=sampled, vae=vae)
    node('SaveImage', images=pixels, filename_prefix="frame")
    return g

def mp4(dest, images, count, width=512, height=288):
    import av
    from fractions import Fraction
    tick = Fraction(1, 16)
    with av.open(str(dest), "w", format="mp4", options={"movflags":"+faststart"}) as out:
        stream = out.add_stream("libx264", rate=16)
        stream.width, stream.height, stream.pix_fmt = width, height, "yuv420p"
        stream.options = {"crf":"16", "preset":"fast"}
        n=0
        for frame in images:
            # Demuxed clips can start at zero again and carry an unrelated MP4 time base.
            frame = frame.reformat(width=width, height=height, format="yuv420p")
            frame.time_base = tick
            frame.pts = n
            frame.pict_type = 0
            out.mux(stream.encode(frame))
            n += 1
            if n%8 == 0:
                emit(90+int(n*9/count), "正在封裝影片")
        if n != count:
            raise ValueError("影片幀數不完整，請重新製作。")
        out.mux(stream.encode())
    with av.open(str(dest), "r") as check:
        track = check.streams.video[0]
        if (track.frames != count or track.duration is None
                or track.duration * track.time_base != count * tick):
            raise ValueError("影片時間軸或幀數不正確，請重新製作。")

def frames(files):
    from PIL import Image
    import av
    for f in files:
        with Image.open(f) as im:
            yield av.VideoFrame.from_image(im.convert('RGB'))

def clips(paths):
    import av
    for name in paths:
        with av.open(name, format='mp4') as f:
            yield from f.decode(video=0)

def server(base, models, port, log):
    runtime = Path(sys.executable).parent.parent / 'ComfyUI'
    env = dict(os.environ, HF_HUB_OFFLINE="1", TRANSFORMERS_OFFLINE="1",
               HF_HUB_DISABLE_TELEMETRY="1", DO_NOT_TRACK="1", PYTHONUTF8="1",
               PIP_NO_INDEX="1", NO_PROXY="*", PYTHONDONTWRITEBYTECODE="1")
    cache = base.parent / "cache"
    cache.mkdir(exist_ok=True)
    for name in ("TEMP","TMP","XDG_CACHE_HOME","TORCH_HOME","HF_HOME","CUDA_CACHE_PATH",
                 "TRITON_CACHE_DIR","TORCHINDUCTOR_CACHE_DIR","MPLCONFIGDIR","NUMBA_CACHE_DIR"):
        env[name] = str(cache/name)
        Path(env[name]).mkdir(exist_ok=True)
    return subprocess.Popen([sys.executable, "-B", "-s", "-Xutf8", "-c", guard+
        "sys.argv.pop(0)\nrunpy.run_path(sys.argv[0],run_name='__main__')", str(runtime/"main.py"),
        "--listen","127.0.0.1","--port",str(port),"--disable-auto-launch","--disable-all-custom-nodes",
        "--disable-partner-nodes","--offline","--disable-metadata","--disable-assets","--disable-comfy-compiler",
        "--base-directory", str(base), "--models-directory", str(models),
        "--database-url","sqlite:///:memory:", "--reserve-vram", "1.5"],
        cwd=runtime, env=env, stdin=subprocess.DEVNULL, stdout=log, stderr=log,
        creationflags=subprocess.CREATE_NO_WINDOW)

async def render(task, base):
    import aiohttp, psutil
    with socket.socket() as probe:
        probe.bind(('127.0.0.1',0))
        port=probe.getsockname()[1]
    url=f'http://127.0.0.1:{port}'
    client=uuid.uuid4().hex
    graph=workflow(task)
    with (base/'engine.log').open('wb') as log:
        proc=server(base, task['models'],port,log)
    try:
        emit(4, "啟動本機創作引擎", pid=proc.pid)
        async with aiohttp.ClientSession(url,trust_env=False,timeout=aiohttp.ClientTimeout(total=60)) as session:
            for _ in range(600):
                if proc.poll() is not None:
                    raise RuntimeError(f"引擎啟動失敗，結束碼 {proc.returncode}")
                try:
                    if any(c.laddr == ('127.0.0.1',port) and c.status=='LISTEN'
                           for c in psutil.Process(proc.pid).net_connections(kind='tcp')):
                        break
                except psutil.NoSuchProcess:
                    raise RuntimeError("引擎已中止")
                await asyncio.sleep(.3)
            else:
                raise RuntimeError("啟動逾時，請檢查引擎與顯示卡")
            async with session.ws_connect('/ws?clientId='+client,heartbeat=45) as ws:
                async with session.post('/api/prompt',json={"prompt":graph,"client_id":client}) as res:
                    data=await res.json()
                    if 'prompt_id' not in data:
                        raise ValueError(str(data.get("node_errors") or data.get("error"))[:500])
                    ticket=data['prompt_id']
                pct=6
                async for event in ws:
                    if event.type != aiohttp.WSMsgType.TEXT:
                        continue
                    msg=event.json()
                    d=msg['data']
                    if not isinstance(d,dict) or d.get('prompt_id') != ticket:
                        continue
                    event_type=msg['type']
                    if event_type=='execution_success':
                        return
                    if event_type in ('execution_error','execution_interrupted'):
                        raise RuntimeError(d.get('node_type','')+' '+d.get('exception_message','引擎中斷')[:450])
                    if event_type=='executing' and d.get('node') in graph:
                        cls=graph[d['node']]['class_type']
                        emit(pct, '處理節點 · '+cls)
                    if event_type=='progress':
                        done,total=d['value'],max(d['max'],1)
                        cls=graph.get(str(d.get('node')),{}).get('class_type','')
                        if cls in ('KSampler','SamplerCustomAdvanced'):
                            stages=[k for k,node in graph.items() if node['class_type'] in ('KSampler','SamplerCustomAdvanced')]
                            part=stages.index(str(d['node']))
                            pct=max(pct,10+int((part+done/total)*70/len(stages)))
                        elif cls=='UnwrapMesh':
                            pct=max(pct,80+int(done*10/total))
                        emit(pct,f'{cls} · {done} / {total}')
                raise RuntimeError('本機引擎連線中斷，請重新製作')
    finally:
        if proc.poll() is None:
            proc.terminate()
        proc.wait(timeout=15)

def run(t):
    base=Path(t['work'])
    out=Path(t['dest'])
    if out.exists():
        raise FileExistsError("作品已存在")
    kind=t['kind']
    if kind=='turntable':
        mp4(out, frames_glb(t['files'][0]), 80)
        return {}
    if kind=='join':
        mp4(out, clips(t['files']), 80*len(t['files']),t["width"],t["height"])
        return {}
    if t['files']:
        from PIL import Image, ImageOps
        (base/'input').mkdir(exist_ok=True)
        for i,path in enumerate(t['files']):
            with Image.open(path) as im:
                if im.width*im.height>25000000 or im.format not in ('PNG','JPEG','WEBP'):
                    raise ValueError("請使用 2500 萬像素內的 PNG、JPEG 或 WebP")
                im=ImageOps.exif_transpose(im).convert('RGB')
                if kind=='edit':
                    if len(t['files'])==1:
                        im=ImageOps.fit(im,(t['width'],t['height']))
                    else:
                        im.thumbnail((640,640))
                        im=ImageOps.pad(im, (640,640), color='white')
                if kind=='mesh': im=foreground(im)
                im.save(base/'input'/(f'input{i}.png' if i else 'input.png'))
    asyncio.run(render(t,base))
    files=sorted((base/'output').glob('frame*.png'))
    if kind=='video':
        if len(files)!=81:
            raise ValueError(f"影片只收到 {len(files)} / 81 幀")
        mp4(out, frames(files[:80]),80,t["width"],t["height"])
    elif kind=='mesh':
        return finish_mesh(base,out)
    else:
        if len(files)!=1:
            raise ValueError('未收到完整圖片')
        shutil.copyfile(files[0],out)
    return {}

if __name__=="__main__":
    task=json.loads(sys.stdin.buffer.readline())
    try:
        result=run(task)
        # Only remove private intermediates after the encoder has closed the result.
        work=Path(task['work'])
        for folder,pattern in [('input','input.png'),('input','input1.png'),('output','frame*.png'),('output','object*.glb')]:
            parent=work/folder
            if parent.is_dir() and not parent.is_symlink() and not parent.is_junction():
                for path in parent.glob(pattern):
                    if path.is_file() and not path.is_symlink():
                        path.unlink(missing_ok=True)
        emit(100,'完成',**result)
    except Exception as exc:
        emit(0,'失敗',error=(str(exc) or type(exc).__name__)[:600])
        raise

