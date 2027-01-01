// SPDX-FileCopyrightText: 2026 Gaze Chinese contributors
// SPDX-License-Identifier: GPL-3.0-or-later

// Exercise the actual PAM messages and extension handlers together. In particular,
// moving PAM source files upstream must not silently restore English prompts.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {readFile, readdir} from 'node:fs/promises';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';
import vm from 'node:vm';

const read = path => readFile(new URL(`../${path}`, import.meta.url), 'utf8');
const pam = await read('crates/pam-gaze/src/core/mod.rs');
const auth = await read('crates/pam-gaze/src/auth.rs');
const pamText = name => {
    const match = (pam + auth).match(new RegExp(`const ${name}: &str =\\s*"([^"]+)"`));
    assert.ok(match, `PAM message ${name} must remain covered`);
    return match[1];
};
const prompts = ['CONFIRMATION_PROMPT', 'LOOK_PROMPT', 'LOOK_OR_PASSWORD_PROMPT',
    'LOOK_AFTER_PASSWORD_PROMPT', 'FACE_VERIFIED', 'FACE_NOT_RECOGNIZED',
    'FACE_NOT_DETECTED', 'FACE_TOO_DARK', 'FACE_TIMED_OUT', 'FACE_UNAVAILABLE',
    'FACE_PASSWORD_REQUIRED', 'KEYRING_UNAVAILABLE',
    'TYPED_CONFIRMATION_PROMPT', 'FINISH_PROMPT_HINT'];

test('PAM terminal and graphical prompts stay Chinese after upstream sync', () => {
    for (const name of prompts) {
        assert.match(pamText(name), /[\u4e00-\u9fff]/, name);
        assert.doesNotMatch(pamText(name), /Face Verified|Please |Enter your password/, name);
    }
    assert.match(pam, /PAM_PROMPT_ECHO_OFF, "密码："/);
    assert.equal(pamText('FACE_VERIFIED'), '人脸已验证。');
});

function arrow(source, name) {
    const start = source.indexOf(`const ${name} =`);
    assert.notEqual(start, -1, name);
    const end = source.indexOf('\nconst ', start + 1);
    assert.notEqual(end, -1, name);
    return source.slice(start, end);
}

for (const desktop of ['gnome-shell', 'cinnamon']) {
    const source = await read(`integrations/${desktop}/extension.js`);
    const constants = [...source.matchAll(/const (GAZE_[A-Z_]+) = "([^"]+)";/g)]
        .map(match => match[0]).join('\n');
    const handlers = ['safeGettext', 'isConfirmationMessage', 'isCameraHintMessage',
        'isFaceVerifiedMessage', 'enterConfirmMode', 'respondToConfirm']
        .map(name => arrow(source, name)).join('\n');
    const errorHandler = desktop === 'gnome-shell' ? 'getInternalErrorMessage' : 'translatePamError';
    const errorHandlers = ['INTERNAL_ERROR_MAP',
        ...(desktop === 'cinnamon' ? ['GENERIC_ERROR_MAP'] : []), errorHandler]
        .map(name => arrow(source, name)).join('\n');
    const context = vm.createContext({
        _: text => text,
        activeExtensionInstance: null,
        CONFIRMATION_QUESTION: 'Face Verified. Press Enter to confirm.',
        CONFIRMATION_DIALOG_LABEL: 'Face verified. Press Enter or click Authenticate to confirm.',
        FACE_HINT_TEXT: '(or look at the camera)',
        cancelDelayedReset() {},
        hideFaceHint() {},
    });
    const api = vm.runInContext(`${constants}\n${handlers}\n${errorHandlers}\n({safeGettext,
        isConfirmationMessage, isCameraHintMessage, isFaceVerifiedMessage,
        enterConfirmMode, respondToConfirm, passwordRequired: ${errorHandler}})`, context);

    test(`${desktop}: admin password refusals stay Chinese without confirming authentication`, () => {
        const expected = pamText('FACE_PASSWORD_REQUIRED');
        assert.equal(api.passwordRequired('GAZE_MSG_PASSWORD_REQUIRED'), expected);
        assert.equal(api.passwordRequired('GAZE_MSG_KEYRING_UNAVAILABLE'), pamText('KEYRING_UNAVAILABLE'));
        assert.equal(api.safeGettext("Changing Gaze's settings or faces needs your password."), expected);
        assert.equal(api.isFaceVerifiedMessage(expected), false);
        assert.equal(api.isConfirmationMessage(expected), false);
    });

    test(`${desktop}: old PAM messages display in Chinese during upgrades`, () => {
        for (const text of ['Face Verified.', 'Face Verified. Press Enter to continue.',
            'Please look at the camera', 'Please look at the camera or enter password',
            'Face not recognized. Enter your password.', 'Face not detected. Enter your password.',
            'Face authentication timed out. Enter your password.',
            'Face authentication unavailable. Enter your password.',
            'Keyring unlock unavailable. Enter your password.',
            'Keyring unlock unavailable. Please enter your password.']) {
            assert.match(api.safeGettext(text), /[\u4e00-\u9fff]/, text);
        }
        assert.equal(api.safeGettext('alice-work'), 'alice-work', 'user text stays intact');
    });

    test(`${desktop}: localized PAM events retain their meaning`, () => {
        assert.equal(api.isFaceVerifiedMessage(pamText('FACE_VERIFIED')), true);
        assert.equal(api.isFaceVerifiedMessage('GAZE_MSG_FACE_VERIFIED'), true);
        assert.equal(api.isFaceVerifiedMessage('Face Verified.'), true);
        for (const name of ['LOOK_PROMPT', 'LOOK_OR_PASSWORD_PROMPT'])
            assert.equal(api.isCameraHintMessage(pamText(name)), true);
        assert.equal(api.isFaceVerifiedMessage(pamText('FACE_NOT_RECOGNIZED')), false);
    });

    for (const question of ['GAZE_REQUIRE_CONFIRMATION',
        'Face Verified. Press Enter to confirm.', '人脸已验证。按回车键确认。']) {
        test(`${desktop}: explicit confirmation answers the matching PAM protocol: ${question}`, () => {
            assert.equal(api.isConfirmationMessage(question), true);
            const answers = [];
            const dialog = {_session: {response: answer => answers.push(answer)}, _ensureOpen() {}};
            api.enterConfirmMode(dialog, question === 'GAZE_REQUIRE_CONFIRMATION');
            assert.deepEqual(answers, [], 'showing a prompt must not confirm it');
            api.respondToConfirm(dialog);
            assert.deepEqual(answers, [question === 'GAZE_REQUIRE_CONFIRMATION' ? 'GAZE_CONFIRMED' : '']);
        });
    }
}

test('Omarchy recognizes the actual localized PAM confirmation and still requires a click', async () => {
    const source = await read('integrations/omarchy/Service.qml');
    const question = source.match(/faceConfirmationPrompt: "([^"]+)"/)[1];
    assert.equal(question, pamText('TYPED_CONFIRMATION_PROMPT'));
    const body = source.match(/  function handleFaceConversation\(\) \{([\s\S]*?)\n  \}/)[1];
    for (const message of [question, "Face Verified. Type 'yes' to confirm."]) {
        const answers = [];
        const context = vm.createContext({
            faceAuthenticating: true, faceConfirming: false, faceConfirmationPrompt: question,
            facePam: {active: true, responseRequired: true, message, respond: text => answers.push(text)},
            faceTimeoutTimer: {stop() {}}, setFaceMessage() {}, runWake() {},
            stopFace() { assert.fail('a recognized prompt must not abort authentication'); },
            armBlankTimer() {},
        });
        vm.runInContext(`(function() {${body}})()`, context);
        assert.equal(context.faceConfirming, true);
        assert.deepEqual(answers, []);
        const confirm = source.match(/  function confirmFace\(\) \{([\s\S]*?)\n  \}/)[1];
        vm.runInContext(`(function() {${confirm}})()`, context);
        assert.deepEqual(answers, ['yes']);
    }
});

test('daemon refusal diagnostics shown by GUI and CLI stay Chinese', async () => {
    const source = await read('crates/gazed/src/daemon/mod.rs');
    for (const name of ['DURESS_LOCKED_DIAGNOSTIC', 'LID_CLOSED_DIAGNOSTIC',
        'DURESS_MODEL_MISSING_DIAGNOSTIC', 'LIVENESS_GATE_DIAGNOSTIC',
        'ATTENTION_MODEL_MISSING_DIAGNOSTIC', 'ATTENTION_HELD_DIAGNOSTIC',
        'ATTENTION_GATE_DIAGNOSTIC', 'OTHER_CAMERA_NO_MATCH_DIAGNOSTIC']) {
        const message = source.match(new RegExp(`const ${name}: &str =\\s*"([^"]+)"`));
        assert.ok(message, name);
        assert.match(message[1], /[\u4e00-\u9fff]/, name);
    }
});

function translatedMessages(po) {
    const messages = new Map();
    const decode = value => [...value.matchAll(/^("(?:\\.|[^"\\])*")$/gm)]
        .map(([, quoted]) => JSON.parse(quoted)).join('');
    for (const entry of po.split(/\n\n+/)) {
        if (/^#,[^\n]*\bfuzzy\b/m.test(entry)) continue;
        const fields = entry.match(/^msgid (.+(?:\n".*")*)(?:\nmsgid_plural .+)?\nmsgstr(?:\[0\])? (.+(?:\n".*")*)/m);
        if (fields) messages.set(decode(fields[1]), decode(fields[2]));
    }
    return messages;
}

test('new and existing GTK, KDE and GNOME settings keep visible labels Chinese', async () => {
    const catalogs = new Map(await Promise.all([
        ['crates/gaze-gui/src', 'crates/gaze-gui/po/zh_CN.po'],
        ['integrations/kde/kcm', 'integrations/kde/kcm/po/zh_CN/kcm_gaze.po'],
        ['integrations/gnome-shell', 'integrations/gnome-shell/po/zh_CN.po'],
    ].map(async ([root, po]) => [root, translatedMessages(await read(po))])));
    const paths = [];
    const visit = async path => {
        for (const entry of await readdir(new URL(`../${path}/`, import.meta.url), {withFileTypes: true})) {
            const child = `${path}/${entry.name}`;
            if (entry.isDirectory() && entry.name !== 'po') await visit(child);
            else if (/\.(rs|qml|cpp)$/.test(child) || child.endsWith('/prefs.js')) paths.push(child);
        }
    };
    await Promise.all([...catalogs.keys()].map(visit));
    const technical = /^(Gaze|RGB|IR|TPM|CPU|NPU|GPU|OpenVINO|KWallet|Intel OpenVINO|AMD Ryzen AI|Gaze \{\}|RGB \{\}|IR \{\})$/;
    for (const path of paths) {
        const source = (await read(path)).split('#[cfg(test)]')[0];
        const catalog = [...catalogs].find(([root]) => path.startsWith(root + '/'))[1];
        const labels = source.matchAll(/(?:(\.(?:title|subtitle|label|placeholder_text|set_title|set_subtitle|set_label))\s*\(\s*|\b(trf?|i18np?|qsTr|_)\s*\(\s*)(["'])([^"'\n]*)\3/g);
        for (const [, , translate, quote, literal] of labels) {
            const label = quote === '"' ? JSON.parse(quote + literal + quote) : literal;
            if (!label || /[\u4e00-\u9fff]/.test(label) || technical.test(label) || !/[A-Za-z]/.test(label)) continue;
            assert.ok(translate && /[\u4e00-\u9fff]/.test(catalog.get(label) ?? ''),
                `${path}: missing Simplified Chinese text for ${label}`);
        }
    }
});

test('Omarchy timeout and fingerprint failure notices remain Chinese', async () => {
    const service = await read('integrations/omarchy/Service.qml');
    const timeout = service.match(/id: faceTimeoutTimer[\s\S]*?root\.setFaceMessage\("([^"]+)"/);
    assert.ok(timeout);
    assert.match(timeout[1], /[\u4e00-\u9fff]/);
    const view = await read('integrations/omarchy/LockView.qml');
    const notice = view.match(/id: fingerprintNotice[\s\S]*?\n\s+text: "([^"]+)"/);
    assert.ok(notice);
    assert.match(notice[1], /[\u4e00-\u9fff]/);
});

test('CLI command descriptions and option help remain Chinese', async () => {
    const source = await read('crates/gaze-cli/src/main.rs');
    const commands = source.slice(source.indexOf('enum Commands {'),
        source.indexOf('async fn handle_enroll('));
    const descriptions = [...commands.matchAll(/(?:^\s*\/\/\/ (.+)|\bhelp = "([^"]+)")/gm)];
    assert.ok(descriptions.length > 30, 'cover the CLI command and option tree');
    for (const [, doc, help] of descriptions)
        assert.match(doc ?? help, /[\u4e00-\u9fff]/, doc ?? help);
});

test('Hyprlock removal displays the shipped Chinese notice', () => {
    const path = new URL('../packaging/scriptlets/postrm-hyprlock.sh', import.meta.url);
    const output = execFileSync('sh', [fileURLToPath(path), 'remove'], {encoding: 'utf8'});
    assert.match(output, /PAM 服务已移除/);
    assert.match(output, /hyprlock-gaze/);
    assert.doesNotMatch(output, /service removed|will fall back/);
});


test('configuration values and PAM protocol tokens stay untranslated', async () => {
    const config = await read('crates/gaze-core/src/config/mod.rs');
    const options = [...config.matchAll(/pub const [A-Z_]+_OPTIONS:[\s\S]*?= \[([\s\S]*?)\];/g)];
    assert.ok(options.length >= 7);
    for (const [, values] of options) assert.doesNotMatch(values, /[\u4e00-\u9fff]/);
    const dbus = await read('crates/gaze-core/src/dbus.rs');
    assert.match(dbus, /GAZE_MSG_KEYRING_UNAVAILABLE: &str = "GAZE_MSG_KEYRING_UNAVAILABLE"/);
    assert.match(dbus, /GAZE_CONFIRMED: &str = "GAZE_CONFIRMED"/);
});

test('KDE Face method help and dinit refusal notices are Chinese', async () => {
    const path = new URL('../integrations/kde/gaze-kde-pam', import.meta.url);
    const output = execFileSync('sh', [fileURLToPath(path), '--help'], {encoding: 'utf8'});
    assert.match(output, /enable-face\s+改用 Plasma 6\.8/);
    assert.doesNotMatch(output, /Usage:|Run Gaze|Report what/);
    const wrapper = await read('packaging/dinit/gazed-dinit.sh');
    assert.match(wrapper, /修正原因前 dinit 不会重新启动它/);
    const removal = await read('packaging/scriptlets/prerm-rpm.sh');
    assert.match(removal, /密码仍可使用/);
    assert.doesNotMatch(removal, /Passwords keep working/);
});

test('NPU fallback, Omarchy rescan and RPM failures stay Chinese', async () => {
    const doctor = await read('crates/gaze-cli/src/doctor/acceleration.rs');
    const runtime = await read('crates/gaze-vision/src/inference/runtime.rs');
    assert.match(doctor, /XDNA 1.*暂不支持/);
    assert.match(runtime, /暂不支持 AMD XDNA 1.*改用 CPU/);
    const omarchy = await read('integrations/omarchy/gaze-omarchy');
    assert.match(omarchy, /rescanPlugins .*无法重新扫描/);
    assert.match(omarchy, /wait_for_plugin .*未找到/);
    const install = await read('packaging/scriptlets/postinst-rpm.sh');
    assert.match(install, /无法加载 gaze-gdm-camera SELinux 策略/);
    const removal = await read('packaging/scriptlets/prerm-rpm.sh');
    assert.match(removal, /无法将 authselect 恢复/);
    assert.doesNotMatch(removal, /Gaze Notice|Could not switch/);
});

test('GDM override errors use Chinese action names in daemon responses', async () => {
    const source = await read('crates/gazed/src/daemon/config.rs');
    const actions = [...source.matchAll(/gdm_override_error\("([^"]+)"/g)];
    assert.ok(actions.length >= 4);
    for (const [, action] of actions) assert.match(action, /[\u4e00-\u9fff]/);
});
