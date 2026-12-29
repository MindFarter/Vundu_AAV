package @PACKAGE@;

import android.app.Activity;
import android.content.Intent;
import android.content.res.AssetFileDescriptor;
import android.database.Cursor;
import android.graphics.Color;
import android.net.Uri;
import android.os.Bundle;
import android.provider.OpenableColumns;
import android.view.View;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import java.io.ByteArrayInputStream;
import java.io.FilterInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.HashMap;
import java.util.Map;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import org.json.JSONArray;
import org.json.JSONObject;

/** Shows the player page, and hands it the film that was tapped. Nothing goes to the internet. */
public class Player extends Activity {
    private static final String HOME = "https://player.invalid/";
    private WebView web;
    private FrameLayout all;
    private View full;
    private WebChromeClient.CustomViewCallback leave;
    private ValueCallback<Uri[]> picked;
    private volatile Uri film;

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        web = new WebView(this);
        web.setBackgroundColor(Color.parseColor("@BACK@"));
        web.getSettings().setJavaScriptEnabled(true);
        web.getSettings().setMediaPlaybackRequiresUserGesture(false);
        web.getSettings().setAllowFileAccess(false);
        web.setKeepScreenOn(true);
        web.setWebViewClient(new WebViewClient() {
            @Override public WebResourceResponse shouldInterceptRequest(WebView v, WebResourceRequest r) {
                if (!r.getUrl().toString().startsWith(HOME)) return null;
                try {
                    return answer(r);
                } catch (Exception e) {
                    return reply(404, "text/plain", new ByteArrayInputStream(new byte[0]), new HashMap<String, String>());
                }
            }
            @Override public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) {
                return !r.getUrl().toString().startsWith(HOME);
            }
        });
        web.setWebChromeClient(new WebChromeClient() {
            @Override public boolean onShowFileChooser(WebView v, ValueCallback<Uri[]> to, FileChooserParams p) {
                if (picked != null) picked.onReceiveValue(null);
                picked = to;
                // Phones do not know .vav, so every kind of file is offered.
                Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
                    .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, p.getMode() == FileChooserParams.MODE_OPEN_MULTIPLE);
                startActivityForResult(i, 1);
                return true;
            }
            @Override public void onShowCustomView(View v, CustomViewCallback c) {
                full = v;
                leave = c;
                getWindow().getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY);
                ((FrameLayout) getWindow().getDecorView()).addView(v, new FrameLayout.LayoutParams(-1, -1));
            }
            @Override public void onHideCustomView() {
                if (full == null) return;
                ((FrameLayout) getWindow().getDecorView()).removeView(full);
                getWindow().getDecorView().setSystemUiVisibility(0);
                full = null;
                leave.onCustomViewHidden();
            }
        });
        all = new FrameLayout(this);
        all.setBackgroundColor(Color.parseColor("@BACK@"));
        all.setFitsSystemWindows(true);
        all.addView(web, new FrameLayout.LayoutParams(-1, -1));
        setContentView(all);
        film = getIntent().getData();
        web.loadUrl(HOME);
    }

    @Override protected void onNewIntent(Intent i) {
        super.onNewIntent(i);
        if (i.getData() == null) return;
        film = i.getData();
        web.loadUrl(HOME);
    }

    @Override protected void onActivityResult(int what, int ok, Intent i) {
        super.onActivityResult(what, ok, i);
        if (picked == null) return;
        Uri[] all = null;
        if (ok == RESULT_OK && i != null && i.getClipData() != null) {
            all = new Uri[i.getClipData().getItemCount()];
            for (int n = 0; n < all.length; n++) all[n] = i.getClipData().getItemAt(n).getUri();
        } else if (ok == RESULT_OK && i != null && i.getData() != null) {
            all = new Uri[] { i.getData() };
        }
        picked.onReceiveValue(all);
        picked = null;
    }

    @Override public void onBackPressed() {
        if (full != null) web.getWebChromeClient().onHideCustomView(); else super.onBackPressed();
    }

    @Override protected void onDestroy() {
        all.removeView(web);
        web.destroy();
        super.onDestroy();
    }

    private WebResourceResponse answer(WebResourceRequest r) throws Exception {
        String path = r.getUrl().getPath();
        Map<String, String> h = new HashMap<>();
        if ("/".equals(path)) return reply(200, "text/html", getAssets().open("player.html"), h);
        if ("/films".equals(path)) {
            JSONArray list = new JSONArray();
            if (film != null) list.put(new JSONObject().put("src", "film").put("name", name(film)));
            return reply(200, "application/json", new ByteArrayInputStream(list.toString().getBytes("UTF-8")), h);
        }
        if (!"/film".equals(path) || film == null) throw new IOException("nothing here");
        AssetFileDescriptor f = getContentResolver().openAssetFileDescriptor(film, "r");
        long size = f.getLength(), from = 0, to = size - 1;
        String want = r.getRequestHeaders().get("Range");
        if (want == null) want = r.getRequestHeaders().get("range");
        Matcher m = Pattern.compile("bytes=(\\d+)-(\\d*)").matcher(want == null ? "" : want);
        boolean part = m.matches();
        if (part) {
            from = Long.parseLong(m.group(1));
            if (!m.group(2).isEmpty()) to = Math.min(to, Long.parseLong(m.group(2)));
            h.put("Content-Range", "bytes " + from + "-" + to + "/" + size);
        }
        h.put("Accept-Ranges", "bytes");
        h.put("Content-Length", String.valueOf(to - from + 1));
        InputStream in = f.createInputStream();
        for (long left = from; left > 0; ) {
            long n = in.skip(left);
            if (n <= 0) { in.close(); throw new IOException("the film is shorter than it should be"); }
            left -= n;
        }
        return reply(part ? 206 : 200, "application/octet-stream", new Some(in, to - from + 1), h);
    }

    private static WebResourceResponse reply(int code, String kind, InputStream body, Map<String, String> h) {
        h.put("Cache-Control", "no-store");
        return new WebResourceResponse(kind, kind.startsWith("text") ? "UTF-8" : null, code, code == 206 ? "Partial Content" : code == 200 ? "OK" : "Not Found", h, body);
    }

    private String name(Uri u) {
        try (Cursor c = getContentResolver().query(u, new String[] { OpenableColumns.DISPLAY_NAME }, null, null, null)) {
            if (c != null && c.moveToFirst() && c.getString(0) != null) return c.getString(0);
        } catch (RuntimeException e) {
            // Some apps do not say the name.
        }
        String n = u.getLastPathSegment();
        return n == null ? "Film" : n;
    }

    /** Only the next few bytes of a stream. */
    private static class Some extends FilterInputStream {
        private long left;
        Some(InputStream in, long n) { super(in); left = n; }
        @Override public int read() throws IOException {
            if (left <= 0) return -1;
            int b = in.read();
            if (b >= 0) left--;
            return b;
        }
        @Override public int read(byte[] b, int at, int n) throws IOException {
            if (left <= 0) return -1;
            int got = in.read(b, at, (int) Math.min(n, left));
            if (got > 0) left -= got;
            return got;
        }
        @Override public int available() throws IOException { return (int) Math.min(in.available(), left); }
    }
}
