package @PACKAGE@;

import android.app.Activity;
import android.content.Intent;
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
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import org.json.JSONArray;
import org.json.JSONObject;

/** Shows the player page, and hands it the films that were chosen. Nothing goes to the internet. */
public class Player extends Activity {
    private static final String HOME = "https://player.invalid/";
    private WebView web;
    private WebChromeClient chrome;
    private FrameLayout all;
    private View full;
    private WebChromeClient.CustomViewCallback leave;
    private volatile List<Uri> films = new ArrayList<>();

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
            // Without @Override, so that Android 6's free tools can build it too (tests/android.py).
            public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) {
                return !r.getUrl().toString().startsWith(HOME);
            }
        });
        chrome = new WebChromeClient() {
            @Override public boolean onShowFileChooser(WebView v, ValueCallback<Uri[]> to, FileChooserParams p) {
                // The page gets the films from answer(), which knows their names and can read very big ones.
                to.onReceiveValue(null);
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
        };
        web.setWebChromeClient(chrome);
        all = new FrameLayout(this);
        all.setBackgroundColor(Color.parseColor("@BACK@"));
        all.setFitsSystemWindows(true);
        all.addView(web, new FrameLayout.LayoutParams(-1, -1));
        setContentView(all);
        if (getIntent().getData() != null) films.add(getIntent().getData());
        web.loadUrl(HOME);
    }

    @Override protected void onNewIntent(Intent i) {
        super.onNewIntent(i);
        if (i.getData() == null) return;
        List<Uri> one = new ArrayList<>();
        one.add(i.getData());
        films = one;
        web.loadUrl(HOME);
    }

    @Override protected void onActivityResult(int what, int ok, Intent i) {
        super.onActivityResult(what, ok, i);
        if (ok != RESULT_OK || i == null) return;
        List<Uri> all = new ArrayList<>();
        if (i.getClipData() != null) for (int n = 0; n < i.getClipData().getItemCount(); n++) all.add(i.getClipData().getItemAt(n).getUri());
        else if (i.getData() != null) all.add(i.getData());
        if (all.isEmpty()) return;
        films = all;
        web.evaluateJavascript("fetch('films').then(r => r.json()).then(l => show(l, true))", null);
    }

    /** Leaving the app pauses the film. */
    @Override protected void onStop() {
        super.onStop();
        web.evaluateJavascript("document.querySelector('aav-player').pause()", null);
    }

    @Override public void onBackPressed() {
        if (full != null) chrome.onHideCustomView(); else super.onBackPressed();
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
            for (int n = 0; n < films.size(); n++) {
                String name = name(films.get(n));
                list.put(new JSONObject().put("src", "film/" + n + "/" + Uri.encode(name)).put("name", name));
            }
            return reply(200, "application/json", new ByteArrayInputStream(list.toString().getBytes("UTF-8")), h);
        }
        // film/0/Name.vav/100-199 is the second hundred bytes of the first film. A Range header would not do:
        // Android's own web view then skips that far once more, in whatever it is given.
        Matcher m = Pattern.compile("/film/(\\d+)/.*/(\\d+)-(\\d+)", Pattern.DOTALL).matcher(path);
        if (!m.matches() || Integer.parseInt(m.group(1)) >= films.size()) throw new IOException("nothing here");
        long from = Long.parseLong(m.group(2)), to = Long.parseLong(m.group(3));
        InputStream in = getContentResolver().openAssetFileDescriptor(films.get(Integer.parseInt(m.group(1))), "r").createInputStream();
        for (long left = from; left > 0; ) {
            long n = in.skip(left);
            if (n <= 0) { in.close(); throw new IOException("the film is shorter than it should be"); }
            left -= n;
        }
        return reply(200, "application/octet-stream", new Some(in, to - from + 1), h);
    }

    private static WebResourceResponse reply(int code, String kind, InputStream body, Map<String, String> h) {
        h.put("Cache-Control", "no-store");
        return new WebResourceResponse(kind, kind.startsWith("text") ? "UTF-8" : null, code, code == 200 ? "OK" : "Not Found", h, body);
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
