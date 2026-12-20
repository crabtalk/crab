import { mount } from "svelte";
import Message from "./Message.svelte";
import "./message.css";

mount(Message, { target: document.getElementById("app")! });
