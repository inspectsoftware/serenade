Generated tones, 440 Hz left and 660 Hz right, cut in two after 150,123 of 432,000 frames. `a` and `b` joined must sound like one tone.

```
ffmpeg -f lavfi -i "aevalsrc=0.25*sin(2*PI*440*t)|0.25*sin(2*PI*660*t):s=48000:d=9" -c:a pcm_f32le whole.wav
ffmpeg -i whole.wav -af atrim=end_sample=150123 -c:a pcm_f32le a.wav
ffmpeg -i whole.wav -af atrim=start_sample=150123,asetpts=PTS-STARTPTS -c:a pcm_f32le b.wav
ffmpeg -i a.wav -c:a libopus -b:a 96k -cues_to_front 1 -cluster_time_limit 1000 -fflags +bitexact -flags:a +bitexact a.webm
ffmpeg -i b.wav -c:a libopus -b:a 96k -cues_to_front 1 -cluster_time_limit 1000 -fflags +bitexact -flags:a +bitexact b.webm
ffmpeg -i b.wav -c:a libopus -vbr off -b:a 480k -cues_to_front 1 -cluster_time_limit 1000 -fflags +bitexact -flags:a +bitexact b_large.webm
ffmpeg -i b.wav -ar 44100 -c:a aac -b:a 96k -fflags +bitexact -flags:a +bitexact -movflags +faststart b.m4a
ffmpeg -i b.wav -ar 44100 -c:a aac -b:a 96k -f segment -segment_time 2 -segment_format adts b%d.aac
```
