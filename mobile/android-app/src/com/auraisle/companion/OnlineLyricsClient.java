package com.auraisle.companion;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.net.URLEncoder;
import java.nio.charset.StandardCharsets;
import java.util.LinkedHashMap;
import java.util.Locale;
import java.util.Map;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * 手机端在线逐字歌词兜底获取（网易云 YRC / LRC / 翻译 LRC）。
 * 仅在电脑端暂未返回同步歌词或无歌词时触发，带 LRU 内存缓存与字节上限保护。
 */
public final class OnlineLyricsClient {
    public static final class Result {
        public final String lrc;
        public final String enhancedRaw;
        public final String translationLrc;

        Result(String lrc, String enhancedRaw, String translationLrc) {
            this.lrc = lrc == null ? "" : lrc;
            this.enhancedRaw = enhancedRaw == null ? "" : enhancedRaw;
            this.translationLrc = translationLrc == null ? "" : translationLrc;
        }

        public boolean hasSyncedContent() {
            return (!enhancedRaw.isEmpty() && enhancedRaw.contains("<"))
                    || (!lrc.isEmpty() && lrc.contains("["));
        }
    }

    private static final int MAX_CACHE = 24;
    private static final int MAX_BODY_BYTES = 256 * 1024;
    private static final int TIMEOUT_MS = 4000;
    private static final String UA = "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Mobile Safari/537.36";

    private static final Pattern YRC_LINE_RE = Pattern.compile("^\\[(\\d+),(\\d+)](.*)$");
    private static final Pattern YRC_WORD_RE = Pattern.compile("\\((\\d+),(\\d+),\\d+\\)([^(]*)");

    private static final Map<String, Result> CACHE = new LinkedHashMap<String, Result>(MAX_CACHE + 1, 0.75f, true) {
        @Override
        protected boolean removeEldestEntry(Map.Entry<String, Result> eldest) {
            return size() > MAX_CACHE;
        }
    };

    private OnlineLyricsClient() {}

    public static Result fetch(String title, String artist, long durationMs) {
        String t = title == null ? "" : title.trim();
        String a = artist == null ? "" : artist.trim();
        if (t.isEmpty()) return null;

        String key = (t + "|" + a).toLowerCase(Locale.US);
        synchronized (CACHE) {
            if (CACHE.containsKey(key)) {
                return CACHE.get(key);
            }
        }

        Result res = null;
        try {
            long songId = searchNeteaseId(t, a, durationMs);
            if (songId > 0L) {
                res = fetchNeteaseLyrics(songId);
            }
        } catch (Throwable ignored) {}

        if (res != null && res.hasSyncedContent()) {
            synchronized (CACHE) {
                CACHE.put(key, res);
            }
            return res;
        }
        return null;
    }

    private static long searchNeteaseId(String title, String artist, long durationMs) {
        try {
            String query = artist.isEmpty() ? title : (title + " " + artist);
            String enc = URLEncoder.encode(query, "UTF-8");
            String url = "https://music.163.com/api/search/get/web?csrf_token=&s=" + enc + "&type=1&offset=0&limit=6";
            String body = httpGet(url, "https://music.163.com/");
            if (body == null || body.isEmpty()) return -1L;

            JSONObject root = new JSONObject(body);
            JSONObject result = root.optJSONObject("result");
            if (result == null) return -1L;
            JSONArray songs = result.optJSONArray("songs");
            if (songs == null || songs.length() == 0) return -1L;

            String normTitle = normalize(title);
            String normArtist = normalize(artist);
            long bestId = -1L;
            int bestScore = Integer.MIN_VALUE;

            for (int i = 0; i < songs.length(); i++) {
                JSONObject s = songs.optJSONObject(i);
                if (s == null) continue;
                long id = s.optLong("id", -1L);
                if (id <= 0L) continue;
                String name = normalize(s.optString("name", ""));
                long dur = s.optLong("duration", 0L);

                int score = 0;
                if (name.equals(normTitle)) score += 60;
                else if (name.contains(normTitle) || normTitle.contains(name)) score += 35;

                JSONArray artists = s.optJSONArray("artists");
                if (artists != null && !normArtist.isEmpty()) {
                    StringBuilder ab = new StringBuilder();
                    for (int j = 0; j < artists.length(); j++) {
                        JSONObject ar = artists.optJSONObject(j);
                        if (ar != null) {
                            if (ab.length() > 0) ab.append(' ');
                            ab.append(normalize(ar.optString("name", "")));
                        }
                    }
                    String arAll = ab.toString();
                    if (!arAll.isEmpty() && (arAll.contains(normArtist) || normArtist.contains(arAll))) {
                        score += 45;
                    } else {
                        String firstArtist = normArtist.split("[/,&、\\s]+")[0];
                        if (!firstArtist.isEmpty() && arAll.contains(firstArtist)) {
                            score += 28;
                        }
                    }
                }
                if (durationMs > 0L && dur > 0L) {
                    long diff = Math.abs(dur - durationMs);
                    if (diff < 2000L) score += 25;
                    else if (diff < 5000L) score += 12;
                    else if (diff > 20_000L) score -= 25;
                }
                score -= i * 2;
                if (score > bestScore) {
                    bestScore = score;
                    bestId = id;
                }
            }
            return bestScore >= 10 ? bestId : songs.optJSONObject(0).optLong("id", -1L);
        } catch (Throwable ignored) {
            return -1L;
        }
    }

    private static Result fetchNeteaseLyrics(long songId) {
        try {
            String url = "https://music.163.com/api/song/lyric?id=" + songId + "&lv=1&tv=1&yv=1";
            String body = httpGet(url, "https://music.163.com/");
            if (body == null || body.isEmpty()) return null;

            JSONObject root = new JSONObject(body);
            JSONObject lrcObj = root.optJSONObject("lrc");
            JSONObject yrcObj = root.optJSONObject("yrc");
            JSONObject tObj = root.optJSONObject("tlyric");

            String lrc = lrcObj != null ? lrcObj.optString("lyric", "") : "";
            String yrc = yrcObj != null ? yrcObj.optString("lyric", "") : "";
            String tLrc = tObj != null ? tObj.optString("lyric", "") : "";

            String enhanced = convertYrcToEnhanced(yrc);
            if (enhanced.isEmpty() && lrc.isEmpty()) return null;
            return new Result(lrc, enhanced, tLrc);
        } catch (Throwable ignored) {
            return null;
        }
    }

    /** 将网易云逐字 YRC `[lineStart,dur](wordStart,wordDur,0)字` 转为 `<mm:ss.mmm>` 增强标签。 */
    private static String convertYrcToEnhanced(String yrc) {
        if (yrc == null || yrc.trim().isEmpty()) return "";
        StringBuilder out = new StringBuilder();
        String[] rows = yrc.split("\\r?\\n");
        for (String raw : rows) {
            String line = raw.trim();
            if (line.isEmpty() || line.startsWith("{")) continue;
            Matcher lm = YRC_LINE_RE.matcher(line);
            if (!lm.matches()) continue;
            long lineStart = safeParseLong(lm.group(1), -1L);
            long lineDur = safeParseLong(lm.group(2), 0L);
            if (lineStart < 0L) continue;
            String rest = lm.group(3);
            if (rest == null || rest.isEmpty()) continue;

            Matcher wm = YRC_WORD_RE.matcher(rest);
            StringBuilder segs = new StringBuilder();
            long endMs = lineStart + Math.max(0L, lineDur);
            boolean any = false;
            while (wm.find()) {
                long ws = safeParseLong(wm.group(1), lineStart);
                long wd = safeParseLong(wm.group(2), 0L);
                String txt = wm.group(3);
                if (txt == null || txt.isEmpty()) continue;
                segs.append('<').append(fmtStamp(ws)).append('>').append(txt);
                endMs = Math.max(endMs, ws + Math.max(0L, wd));
                any = true;
            }
            if (any) {
                out.append('[').append(fmtStamp(lineStart)).append(']')
                        .append(segs)
                        .append('<').append(fmtStamp(endMs)).append(">\n");
            }
        }
        return out.toString();
    }

    private static String fmtStamp(long ms) {
        long safe = Math.max(0L, ms);
        long min = safe / 60_000L;
        long sec = (safe % 60_000L) / 1000L;
        long mil = safe % 1000L;
        return String.format(Locale.US, "%02d:%02d.%03d", min, sec, mil);
    }

    private static long safeParseLong(String s, long fallback) {
        if (s == null) return fallback;
        try {
            return Long.parseLong(s);
        } catch (NumberFormatException ignored) {
            return fallback;
        }
    }

    private static String normalize(String s) {
        if (s == null) return "";
        return s.toLowerCase(Locale.US).replaceAll("\\s+", " ").trim();
    }

    private static String httpGet(String urlStr, String referer) {
        HttpURLConnection conn = null;
        try {
            conn = (HttpURLConnection) new URL(urlStr).openConnection();
            conn.setRequestMethod("GET");
            conn.setConnectTimeout(TIMEOUT_MS);
            conn.setReadTimeout(TIMEOUT_MS);
            conn.setInstanceFollowRedirects(true);
            conn.setRequestProperty("User-Agent", UA);
            if (referer != null) conn.setRequestProperty("Referer", referer);
            int code = conn.getResponseCode();
            if (code < 200 || code >= 300) return null;
            try (InputStream is = conn.getInputStream()) {
                ByteArrayOutputStream bos = new ByteArrayOutputStream();
                byte[] buf = new byte[4096];
                int n;
                int total = 0;
                while ((n = is.read(buf)) != -1) {
                    total += n;
                    if (total > MAX_BODY_BYTES) break;
                    bos.write(buf, 0, n);
                }
                return new String(bos.toByteArray(), StandardCharsets.UTF_8);
            }
        } catch (Throwable ignored) {
            return null;
        } finally {
            if (conn != null) {
                try { conn.disconnect(); } catch (Throwable ignored) {}
            }
        }
    }
}
