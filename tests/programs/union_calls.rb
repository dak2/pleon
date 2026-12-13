class Cat
  attr_reader :name

  def initialize(name)
    @name = name
  end

  def speak(times)
    "meow x#{times}"
  end

  def legs
    4
  end
end

class Dog
  attr_reader :name

  def initialize(name)
    @name = name
  end

  def speak(times)
    "woof x#{times}"
  end

  def legs
    4
  end
end

class Puppy < Dog
  def speak(times)
    "yip x#{times}"
  end
end

class Fish
  def legs
    nil
  end
end

def choose_pet(i)
  if i == 0
    Cat.new("tama")
  elsif i == 1
    Dog.new("pochi")
  else
    Puppy.new("koro")
  end
end

def any_animal(i)
  if i < 3
    choose_pet(i)
  else
    Fish.new
  end
end

i = 0
while i < 3
  pet = choose_pet(i)
  puts "#{pet.name}: #{pet.speak(i + 1)}"
  i += 1
end
i = 0
while i < 4
  p = any_animal(i)
  puts p.legs.nil? ? "no legs" : p.legs
  i += 1
end

module Greets
  def greet
    "hi, #{who}"
  end

  def who
    "someone"
  end
end

class Owl
  include Greets

  def who = "owl"

  def mark(by:, times: 1)
    "#{by} x#{times}"
  end

  def hush
    puts "hoo"
  end
end

class Newt
  include Greets

  def who = "newt"

  def mark(by:, times: 1)
    "#{by} #{times}"
  end

  def hush
    puts "..."
  end
end

def small(i) = i == 0 ? Owl.new : Newt.new

i = 0
while i < 2
  s = small(i)
  puts s.greet
  puts s.mark(by: "me", times: i + 2)
  puts s.mark(by: "you")
  s.hush
  i += 1
end
