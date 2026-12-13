def gc_words(n)
  out = {} #: Hash[String, Array[String]]
  i = 0
  while i < n
    out["k#{i % 7}"] = ["a#{i}", "b#{i}"]
    i += 1
  end
  out
end

def gc_nested(n)
  out = {} #: Hash[Symbol, Hash[Symbol, Array[Integer]]]
  i = 0
  while i < n
    out[:a] = { x: [i, i + 1], y: [i * 2] }
    out[:b] = { z: [i] }
    i += 1
  end
  out
end

def gc_boxed(n)
  out = [] #: Array[Hash[Integer, String]]
  i = 0
  while i < n
    out << { i => "v#{i}" } if i % 50 == 0
    i += 1
  end
  out
end

w = gc_words(3000)
puts w.size
puts w.fetch("k3").size
puts w.fetch("k0").fetch(0).length > 1

h = gc_nested(3000)
puts h.fetch(:a).fetch(:x).fetch(1)
puts h.fetch(:b).fetch(:z).fetch(0)

b = gc_boxed(3000)
puts b.size
puts b.fetch(59).fetch(2950)
puts b.fetch(0).size
