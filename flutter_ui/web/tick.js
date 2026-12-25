let due;
onmessage = ({ data }) => {
  clearTimeout(due);
  due = setTimeout(postMessage, data, null);
};
