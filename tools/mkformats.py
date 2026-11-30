"""Fabrique un echantillon par format : 100 images dont la luminance croit, et des cas difficiles."""
import os, subprocess, sys
out = sys.argv[1]; os.makedirs(out, exist_ok=True)
LUM = "color=black:s={s}:r={r}:d=4,format=gray,geq=lum='20+2*N'"
V = {
 'mp4_h264.mp4': ['-c:v', 'libx264', '-g', '50', '-c:a', 'aac'],
 'mp4_bframes.mp4': ['-c:v', 'libx264', '-g', '250', '-bf', '3', '-c:a', 'aac'],
 'mp4_hevc.mp4': ['-c:v', 'libx265', '-x265-params', 'log-level=none', '-c:a', 'aac'],
 'mkv_h264.mkv': ['-c:v', 'libx264', '-g', '60', '-c:a', 'flac'],
 'mkv_vp9.mkv': ['-c:v', 'libvpx-vp9', '-b:v', '1M', '-c:a', 'libopus'],
 'webm_vp8.webm': ['-c:v', 'libvpx', '-b:v', '2M', '-c:a', 'libvorbis'],
 'webm_av1.webm': ['-c:v', 'libsvtav1', '-preset', '10', '-c:a', 'libopus'],
 'avi_mjpeg.avi': ['-c:v', 'mjpeg', '-q:v', '2', '-c:a', 'pcm_s16le'],
 'avi_xvid.avi': ['-c:v', 'mpeg4', '-q:v', '2', '-bf', '2', '-c:a', 'libmp3lame'],
 'avi_raw.avi': ['-c:v', 'rawvideo', '-c:a', 'pcm_s16le'],
 'mov_prores.mov': ['-c:v', 'prores_ks', '-c:a', 'pcm_s24le'],
 'mov_dnxhr.mov': ['-c:v', 'dnxhd', '-profile:v', 'dnxhr_sq', '-c:a', 'pcm_s16le'],
 'mxf_mpeg2.mxf': ['-c:v', 'mpeg2video', '-q:v', '2', '-c:a', 'pcm_s16le', '-ar', '48000'],
 'mpg_ps.mpg': ['-c:v', 'mpeg2video', '-q:v', '2', '-bf', '2', '-c:a', 'mp2', '-ar', '48000'],
 'vob.vob': ['-c:v', 'mpeg2video', '-q:v', '2', '-c:a', 'ac3', '-ar', '48000', '-f', 'vob'],
 'ts.ts': ['-c:v', 'libx264', '-g', '50', '-c:a', 'aac'],
 'm2ts.m2ts': ['-c:v', 'libx264', '-c:a', 'ac3'],
 'wmv.wmv': ['-c:v', 'wmv2', '-q:v', '2', '-c:a', 'wmav2'],
 'flv.flv': ['-c:v', 'flv', '-q:v', '2', '-c:a', 'libmp3lame', '-ar', '44100'],
 '3gp.3gp': ['-c:v', 'libx264', '-c:a', 'aac'],
 'ogv.ogv': ['-c:v', 'libtheora', '-q:v', '8', '-c:a', 'libvorbis'],
 'nut_ffv1.mkv': ['-c:v', 'ffv1', '-c:a', 'pcm_s16le'],
 'gif.gif': ['-an'],
 'raw.h264': ['-c:v', 'libx264', '-an'],
 'raw.hevc': ['-c:v', 'libx265', '-x265-params', 'log-level=none', '-an'],
 'raw.m2v': ['-c:v', 'mpeg2video', '-q:v', '2', '-an'],
 'raw.y4m': ['-an', '-f', 'yuv4mpegpipe'],
}
A = {'wav.wav': [], 'w64.w64': [], 'mp3.mp3': [], 'flac.flac': [], 'aac.aac': [], 'm4a.m4a': [], 'alac.m4a': ['-c:a', 'alac'], 'ogg.ogg': ['-c:a', 'libvorbis'], 'opus.opus': [],
     'wma.wma': [], 'ac3.ac3': [], 'eac3.eac3': [], 'dts.dts': ['-c:a', 'dca', '-strict', '-2'], 'aiff.aiff': [], 'aif.aif': ['-f', 'aiff'], 'caf.caf': [], 'mp2.mp2': [], 'au.au': [], 'tta.tta': [], 'wv.wv': [], 'mka.mka': [], 'amr.amr': ['-ar', '8000', '-ac', '1'],
     'bwf24_96k.wav': ['-c:a', 'pcm_s24le', '-ar', '96000'], '51.flac': ['-ac', '6'], '8k_mono.wav': ['-ar', '8000', '-ac', '1']}
def run(name, args, pre):
    p = os.path.join(out, name)
    r = subprocess.run(['ffmpeg', '-v', 'error', '-y'] + pre + args + [p], capture_output=True, text=True)
    print(('ok   ' if r.returncode == 0 else 'ECHEC') + ' ' + name, '' if r.returncode == 0 else r.stderr.strip().split('\n')[-1][:110])
for n, a in V.items():
    s = '720x576' if n.startswith(('mxf', 'mpg', 'vob')) else '320x240'
    if 'dnxhr' in n: s = '640x360'
    pre = ['-f', 'lavfi', '-i', LUM.format(s=s, r=25), '-f', 'lavfi', '-i', 'sine=f=440:r=48000:d=4', '-shortest', '-pix_fmt', 'yuv422p10le' if 'prores' in n else 'yuv422p' if 'dnxhr' in n else 'yuvj420p' if 'mjpeg' in n else 'bgr24' if 'avi_raw' in n else 'rgb8' if 'gif' in n else 'yuv420p']
    run(n, a, pre)
for n, a in A.items():
    run(n, a, ['-f', 'lavfi', '-i', 'sine=f=440:r=48000:d=4'])
L = ['-f', 'lavfi', '-i', LUM.format(s='320x240', r=25)]
# Cadence variable : une image sur trois retiree dans la seconde moitie, horodatages conserves.
run('vfr.mkv', ['-vf', "select='not(gt(n,40)*eq(mod(n,3),1))'", '-fps_mode', 'vfr', '-c:v', 'libx264', '-g', '25', '-pix_fmt', 'yuv420p'], L)
run('vfr.mp4', ['-vf', "select='not(gt(n,40)*eq(mod(n,3),1))'", '-fps_mode', 'vfr', '-c:v', 'libx264', '-g', '25', '-pix_fmt', 'yuv420p'], L)
run('tourne_src.mp4', ['-c:v', 'libx264', '-pix_fmt', 'yuv420p'], L)
run('tourne.mp4', ['-c', 'copy'], ['-display_rotation', '90', '-i', os.path.join(out, 'tourne_src.mp4')])
run('anamorphique.mpg', ['-vf', 'setsar=64/45', '-c:v', 'mpeg2video', '-q:v', '2', '-pix_fmt', 'yuv420p'], ['-f', 'lavfi', '-i', LUM.format(s='720x576', r=25)])
run('image_retardee.mkv', ['-map', '0:a', '-map', '1:v', '-c', 'copy'], ['-f', 'lavfi', '-i', 'sine=d=6', '-itsoffset', '1.0', '-i', os.path.join(out, 'tourne_src.mp4')] )
run('image_retardee.mkv', ['-map', '0:a', '-map', '1:v', '-c:v', 'copy', '-c:a', 'flac'], ['-f', 'lavfi', '-i', 'sine=d=6', '-itsoffset', '1.0', '-i', os.path.join(out, 'tourne_src.mp4')])
run('deux_pistes.mkv', ['-map', '0', '-map', '1', '-map', '2', '-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-c:a', 'flac', '-metadata:s:a:0', 'language=jpn', '-metadata:s:a:1', 'language=fre', '-metadata:s:a:1', 'title=VF', '-shortest'],
    L + ['-f', 'lavfi', '-i', 'sine=f=300:d=4', '-f', 'lavfi', '-i', 'sine=f=900:d=4'])
run('entrelace.mpg', ['-c:v', 'mpeg2video', '-q:v', '2', '-flags', '+ilme+ildct', '-pix_fmt', 'yuv420p'], ['-f', 'lavfi', '-i', LUM.format(s='720x576', r=25)])
run('faux_nom.xyz', ['-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-f', 'matroska'], L)
run('pochette.mp3', ['-map', '0', '-map', '1', '-c:v', 'mjpeg', '-frames:v', '1', '-disposition:v', 'attached_pic', '-id3v2_version', '3'], ['-f', 'lavfi', '-i', 'sine=d=3', '-f', 'lavfi', '-i', 'color=red:s=100x100:r=1:d=1'])
