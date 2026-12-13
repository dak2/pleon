def lookup(i)
  i * 10 if i > 0
end

def halve(n)
  return 0 if n.nil?
  n / 2
end

def show_value(v)
  if v.is_a?(Integer)
    "int #{v + 1}"
  elsif v.is_a?(String)
    "str #{v}"
  else
    "nil"
  end
end

def length_of(s)
  s ? s.length : -1
end

def count_set(a, b)
  if a && b
    a + b
  elsif a || b
    1
  else
    0
  end
end

def first_long(words)
  found = nil #: String?
  words.each do |w|
    found = w if found.nil? && w.length > 3
  end
  found
end

class Box
  attr_accessor :item
  attr_reader :weight

  def initialize(weight)
    @weight = weight
    @item = nil
  end

  def total
    sum = weight
    inner = item
    while inner
      sum = sum + inner.weight
      inner = inner.item
    end
    sum
  end
end

puts halve(lookup(3))
puts halve(lookup(-1))
puts show_value(41)
puts show_value("x")
puts show_value(nil)
puts show_value(4611686018427387904)
puts length_of("abc")
puts length_of(nil)
puts count_set(1, 2)
puts count_set(nil, 2)
puts count_set(nil, nil)
puts first_long(["a", "abcd", "abcde"])
puts first_long(["a"]).nil?
b = Box.new(1)
b.item = Box.new(2)
c = b.item
c.item = Box.new(3) unless c.nil?
puts b.total
x = lookup(5)
unless x.nil?
  puts x + 1
end
puts x != nil
puts x == nil
y = lookup(0)
puts(y.nil? ? "none" : "some")
z = 5 #: Integer?
puts z + 1
z = nil
puts z.nil?
t = lookup(2)
if !t.nil? && t > 10
  puts t
end
flag = nil #: bool?
flag = false if t
if flag
  puts "set"
else
  puts flag.nil?
end
n = lookup(1)
if n.nil?
  puts n
end
n = nil
puts n
k = 5 #: Integer?
k += 1
puts k + 1
w = lookup(3)
while w.nil?
  w = 1
end
puts w + 1
