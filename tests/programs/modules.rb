module Greeting
  def greet
    "hello, #{who}"
  end

  def who
    "world"
  end
end

module Loud
  def shout(text)
    "#{text}!"
  end
end

class Person
  include Greeting
  include Loud

  def initialize(name)
    @name = name
  end

  def who
    @name
  end
end

class Robot
  include Greeting
end

class Android < Robot
  def who
    "android"
  end
end

def welcome(g)
  g.greet
end

puts Person.new("ada").greet
bob = Person.new("bob")
puts bob.shout(bob.greet)
puts Robot.new.greet
puts Android.new.greet
puts welcome(Person.new("eve"))
puts welcome(Robot.new)
puts welcome(Android.new)
