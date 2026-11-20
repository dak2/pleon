WORDS = ["gc", "mark", "sweep"]

class Note
  attr_reader :word, :tags

  def initialize(word, tags)
    @word = word
    @tags = tags
  end
end

def er_pick(words, i)
  words[(i * 7 + 2) % words.size]
end

def er_note(words, i, tags)
  Note.new(words[i % words.length], tags)
end

def er_cycle(xs, n)
  (0...n).map { |j| xs[j % xs.size] }
end

def er_build(xs)
  Array.new(3) { |k| xs[k] }
end

def er_one(xs, i)
  v = xs[i % xs.size]
  [v]
end

def er_row(names, i)
  [names[i % 4], names[(i + 1) % 4]]
end

names = %w[alpha beta gamma delta]
puts er_pick(names, 5)
puts er_pick([], 0) rescue puts "#{$!.class}"
note = er_note(names, 6, (0...4).map { |j| WORDS[(j * 5) % WORDS.size] })
puts note.word
p note.tags
p er_cycle([1, 2, 3], 5)
p er_build([4, 5, 6])
p er_row(names, 6)
p er_one([7, 8], -3)

def er_pick_if(xs, flag)
  (0...2).map { |j| flag ? xs[j] : xs[j + 1] }
end
p er_pick_if([1, 2, 3], true)
p er_pick_if([1, 2, 3], false)
