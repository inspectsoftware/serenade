(() => {
  const LOOK_EVERY_MS = 200;
  const TELL_TIME_EVERY_MS = 500;
  const State = { ENDED: 0, PLAYING: 1, PAUSED: 2 };

  let told = "";
  let toldAt = -Infinity;
  let isReady = false;
  let holds = false;

  const send = (news) => window.ipc.postMessage(JSON.stringify(news));

  const tell = (news) => {
    const text = JSON.stringify(news);
    if (text !== told) {
      told = text;
      send(news);
    }
  };

  const milliseconds = (seconds) =>
    Number.isFinite(seconds) ? Math.max(0, Math.round(seconds * 1000)) : 0;

  const findPlayer = () => {
    const player = document.getElementById("movie_player");
    return player?.getPlayerState && player.getVideoData ? player : null;
  };

  const tellTime = (player) => {
    const at = milliseconds(player.getCurrentTime());
    if (Math.abs(at - toldAt) >= TELL_TIME_EVERY_MS) {
      toldAt = at;
      send({ at: { at_ms: at, length_ms: milliseconds(player.getDuration()) } });
    }
  };

  const look = () => {
    const player = findPlayer();
    if (!player) {
      return;
    }
    if (!isReady) {
      isReady = true;
      send("ready");
    }
    const state = player.getPlayerState();
    if (state === State.PAUSED) {
      holds = false;
    } else if (holds && state === State.PLAYING) {
      player.pauseVideo();
      return;
    }
    if (player.getVideoData()?.errorCode) {
      tell("refused");
    } else if (player.classList.contains("ad-showing")) {
      const media = player.querySelector("video");
      const left = milliseconds(media?.duration - media?.currentTime);
      tell({ ad: { left_ms: Math.ceil(left / 1000) * 1000 } });
    } else if (state === State.PLAYING) {
      tell("playing");
      tellTime(player);
    } else if (state === State.PAUSED) {
      tell("paused");
      tellTime(player);
    } else if (state === State.ENDED) {
      tell("ended");
    }
  };

  const obey = {
    play(player) {
      holds = false;
      player?.playVideo();
    },
    pause() {
      holds = true;
    },
    seek(player, { to_ms }) {
      if (!player?.classList.contains("ad-showing")) {
        player?.seekTo(to_ms / 1000, true);
      }
    },
    volume(player, volume) {
      if (volume === 0) {
        player?.mute();
      } else {
        player?.unMute();
        player?.setVolume(volume);
      }
    },
  };

  Object.defineProperty(window, "serenade", {
    value: Object.freeze((order, value) => {
      obey[order](findPlayer(), value);
      look();
    }),
  });

  window.addEventListener(
    "keydown",
    (event) => {
      if (event.key === "Escape" && !document.fullscreenElement) {
        send("escaped");
      }
    },
    true,
  );

  setInterval(look, LOOK_EVERY_MS);
})();
