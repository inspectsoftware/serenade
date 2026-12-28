(() => {
  const PAGE = "music.youtube.com";
  const LOOK_EVERY_MS = 200;
  const PAUSE_IS_REAL_AFTER_MS = 2000;
  const State = { ENDED: 0, PLAYING: 1, PAUSED: 2, CUED: 5 };

  if (location.hostname !== PAGE) {
    return;
  }

  let wish = null;
  let heard = null;
  let isOver = true;
  let pausedSince = null;
  let hasInsisted = false;
  let lastTold = "";

  const tell = (report) => {
    const news = JSON.stringify({ load: wish.load, report });
    if (news !== lastTold) {
      lastTold = news;
      window.ipc.postMessage(news);
    }
  };

  const findPlayer = () => {
    const player = document.getElementById("movie_player");
    return player?.loadVideoById && player.getVideoData ? player : null;
  };

  const milliseconds = (seconds) =>
    Number.isFinite(seconds) ? Math.max(0, Math.round(seconds * 1000)) : 0;

  const refusal = (player) => {
    const answer = player.getPlayerResponse?.();
    const status = answer?.playabilityStatus;
    if (!status || status.status === "OK") {
      return null;
    }
    const about = answer.videoDetails?.videoId;
    if (about && about !== wish.song) {
      return null;
    }
    return { status: String(status.status), reason: String(status.reason ?? "") };
  };

  const finish = (player, report) => {
    isOver = true;
    player.setVolume(0);
    player.pauseVideo();
    tell(report);
  };

  const insistOrGiveIn = (player) => {
    pausedSince ??= Date.now();
    if (!hasInsisted) {
      hasInsisted = true;
      player.playVideo();
    } else if (Date.now() - pausedSince > PAUSE_IS_REAL_AFTER_MS) {
      wish.plays = false;
      tell("paused_itself");
    }
  };

  const look = () => {
    const player = findPlayer();
    if (!player) {
      return;
    }
    const state = player.getPlayerState();
    if (!wish || isOver) {
      if (state === State.PLAYING) {
        player.setVolume(0);
        player.pauseVideo();
      }
      return;
    }
    const media = player.querySelector("video");
    if (player.classList.contains("ad-showing")) {
      tell({ ad: { left_ms: milliseconds(media?.duration - media?.currentTime) } });
      return;
    }
    const shown = player.getVideoData()?.video_id;
    if (shown !== wish.song) {
      if (heard === wish.song) {
        finish(player, "ended");
      }
      return;
    }
    const refused = refusal(player);
    if (refused) {
      finish(player, { refused });
      return;
    }
    if (state === State.ENDED) {
      if (heard === wish.song) {
        finish(player, "ended");
      }
      return;
    }
    if (state === State.PLAYING) {
      heard = shown;
      pausedSince = null;
      hasInsisted = false;
      if (!wish.plays) {
        player.pauseVideo();
      }
    } else if (state === State.PAUSED && wish.plays) {
      insistOrGiveIn(player);
    }
    if (player.getVolume() !== wish.volume) {
      player.setVolume(wish.volume);
    }
    let doing = "loading";
    if (!wish.plays) {
      doing = "paused";
    } else if (state === State.PLAYING) {
      doing = "playing";
    }
    tell({
      sound: {
        doing,
        at_ms: milliseconds(player.getCurrentTime()),
        length_ms: milliseconds(player.getDuration()),
      },
    });
  };

  const start = (player) => {
    const isShown = player.getVideoData()?.video_id === wish.song;
    if (isShown && player.getPlayerState() !== State.ENDED) {
      if (wish.start_ms > 0) {
        player.seekTo(wish.start_ms / 1000, true);
      }
      if (wish.plays) {
        player.playVideo();
      }
    } else {
      player.loadVideoById(wish.song, wish.start_ms / 1000);
    }
  };

  const obey = {
    load(next) {
      wish = next;
      heard = null;
      isOver = false;
      pausedSince = null;
      hasInsisted = false;
      start(findPlayer());
    },
    play() {
      if (wish) {
        wish.plays = true;
        hasInsisted = false;
        pausedSince = null;
        findPlayer()?.playVideo();
      }
    },
    pause() {
      if (wish) {
        wish.plays = false;
        findPlayer()?.pauseVideo();
      }
    },
    seek({ to_ms }) {
      findPlayer()?.seekTo(to_ms / 1000, true);
    },
    volume(volume) {
      if (wish) {
        wish.volume = volume;
      }
    },
    stop() {
      wish = null;
      findPlayer()?.pauseVideo();
    },
  };

  Object.defineProperty(window, "serenade", {
    value: Object.freeze((order, value) => {
      obey[order](value);
      look();
    }),
  });

  const waiting = setInterval(() => {
    const player = findPlayer();
    if (!player) {
      return;
    }
    clearInterval(waiting);
    player.addEventListener("onStateChange", look);
    setInterval(look, LOOK_EVERY_MS);
    window.ipc.postMessage(JSON.stringify("ready"));
  }, LOOK_EVERY_MS);
})();
