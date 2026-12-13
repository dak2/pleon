words = ["b", "a", "b", "c", "b"]
freq = {}
i = 0
while i < words.length
  w = words[i]
  if freq.key?(w)
    freq[w] = freq[w] + 1
  else
    freq[w] = 1
  end
  i += 1
end
freq.each { |k, v| puts k + ": " + v.to_s }

def by_len(words)
  lens = {}
  words.each { |w| lens[w.length] = w }
  lens
end
p by_len(["x", "yy", "zz"])

unused = {}
puts unused.size

def fill(h)
  h["a"] = 1
end
passed = {}
fill(passed)
p passed
