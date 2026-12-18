// Adds "Google Chrome" to navigator.userAgentData, matching the Sec-CH-UA headers
// (see brand.rs for why). Top frame only; workers keep the plain Chromium list.
(() => {
  const proto = window.NavigatorUAData && NavigatorUAData.prototype;
  if (!proto) return;
  const addChrome = (list) => {
    if (!Array.isArray(list) || list.some((b) => b.brand === 'Google Chrome')) return list;
    const chromium = list.find((b) => b.brand === 'Chromium');
    return chromium ? [...list, { brand: 'Google Chrome', version: chromium.version }] : list;
  };

  const brands = Object.getOwnPropertyDescriptor(proto, 'brands');
  if (brands && brands.get) {
    const get = brands.get;
    Object.defineProperty(proto, 'brands', {
      ...brands,
      get() {
        return Object.freeze(addChrome(get.call(this)));
      },
    });
  }

  const high = proto.getHighEntropyValues;
  if (typeof high === 'function') {
    proto.getHighEntropyValues = function (hints) {
      return high.call(this, hints).then((values) => {
        if (values.brands) values.brands = addChrome(values.brands);
        if (values.fullVersionList) values.fullVersionList = addChrome(values.fullVersionList);
        return values;
      });
    };
  }

  const toJSON = proto.toJSON;
  if (typeof toJSON === 'function') {
    proto.toJSON = function () {
      const json = toJSON.call(this);
      if (json && json.brands) json.brands = addChrome(json.brands);
      return json;
    };
  }
})();
