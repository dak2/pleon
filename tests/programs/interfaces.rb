class Crate
  def initialize(n)
    @n = n
  end

  def size = @n
  def label = "crate"
end

class Jar
  def size = 1
  def label = "jar"
end

class BigJar < Jar
  def size = 10
end

class Lid
  def size = 0
end

def sized_text(s)
  "#{s.label}: #{s.size}"
end

def sized_total(xs)
  sum = 0
  xs.each { |x| sum += x.size }
  sum
end

puts sized_text(Crate.new(3))
puts sized_text(Jar.new)
puts sized_text(BigJar.new)
items = [Crate.new(5), Jar.new, BigJar.new] #: Array[_Sized]
puts sized_total(items)
puts Lid.new.size
