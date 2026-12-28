(() => {
  const LOOK_EVERY_MS = 200;
  const State = { ENDED: 0, PLAYING: 1, PAUSED: 2 };

  let told = null;
  let holds = false;

  const tell = (news) => {
    if (news !== told) {
      told = news;
      window.ipc.postMessage(JSON.stringify(news));
    }
  };

  const look = () => {
    const player = document.getElementById("movie_player");
    if (!player?.getPlayerState || !player.getVideoData) {
      return;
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
    } else if (state === State.PLAYING || player.classList.contains("ad-showing")) {
      tell("playing");
    } else if (state === State.PAUSED || state === State.ENDED) {
      tell("paused");
    }
  };

  Object.defineProperty(window, "serenadePause", {
    value: () => {
      holds = true;
      look();
    },
  });

  setInterval(look, LOOK_EVERY_MS);
})();
