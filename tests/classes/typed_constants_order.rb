require_relative "require/typed_constants_lib"

class TcoA
  F = 1.5
  FLAG = true
  N = 5
  def self.f = F
  def self.flag = FLAG
  def self.n = N
end

class TcoC
  A, *B = [1, 2, 3]
  def self.b = B
  def self.a = A
end

puts TcoA.f
puts TcoA.flag
puts TcoA.n
puts TcoC.a
p TcoC.b
puts TcoLib::V.size
